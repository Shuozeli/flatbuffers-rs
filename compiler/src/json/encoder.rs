//! Encode a JSON value into a FlatBuffers binary using a compiled Schema.
//!
//! Values are written in the order of `Parser::ParseTable` of upstream's
//! `idl_parser.cpp` (Apache-2.0), so the bytes are the ones of `flatc`.

use flatc_rs_schema::resolved::{
    ObjectLookupError, ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use flatc_rs_schema::{Attributes, BaseType};
use serde_json::{Map, Number, Value};
use std::cmp::Ordering;
use std::fmt::Display;

use super::decoder::{is_flexbuffer, nested_table_index};
use super::error::{json_type_name, JsonError};
use super::flexbuffer::encode_flexbuffer;
use super::source::{is_marked, string_bytes};
use super::text::number_literal;
use crate::flat_builder::{FlatBuilder, LengthSize, Position};

const MAX_DEPTH: usize = 64;

/// Options controlling JSON -> binary encoding.
#[derive(Debug, Clone, Default)]
pub struct EncoderOptions {
    /// When true, silently skip JSON fields not present in the schema.
    /// When false (default), error on unknown fields.
    pub unknown_json: bool,
    /// When true, emit fields even when they equal the default value.
    pub force_defaults: bool,
    /// Accept an array of bytes for a field with a nested FlatBuffer.
    pub json_nested_bytes: bool,
    /// Write the size of the buffer in front of it.
    pub size_prefixed: bool,
}

/// Encode a JSON value into a FlatBuffers binary.
///
/// `json` must be a JSON object representing the root table.
/// `schema` is the compiled FlatBuffers schema.
/// `root_type` is the name of the root table type.
pub fn json_to_binary(
    json: &Value,
    schema: &ResolvedSchema,
    root_type: &str,
) -> Result<Vec<u8>, JsonError> {
    json_to_binary_with_opts(json, schema, root_type, &EncoderOptions::default())
}

/// Encode a JSON value into a FlatBuffers binary with options.
pub fn json_to_binary_with_opts(
    json: &Value,
    schema: &ResolvedSchema,
    root_type: &str,
    opts: &EncoderOptions,
) -> Result<Vec<u8>, JsonError> {
    let root = find_object_index(schema, root_type)?;
    root_json_to_binary(json, schema, root, opts)
}

/// Like [`json_to_binary_with_opts`], for the table with the index `root`.
pub fn root_json_to_binary(
    json: &Value,
    schema: &ResolvedSchema,
    root: usize,
    opts: &EncoderOptions,
) -> Result<Vec<u8>, JsonError> {
    schema.validate()?;
    Encoder::new(schema, opts).encode(json, root)
}

fn find_object_index(schema: &ResolvedSchema, name: &str) -> Result<usize, JsonError> {
    let index = schema.build_object_index();
    index.resolve(name).map_err(|error| match error {
        ObjectLookupError::NotFound { .. } => JsonError::RootTypeNotFound {
            name: name.to_string(),
        },
        ObjectLookupError::Ambiguous { candidates, .. } => JsonError::AmbiguousRootType {
            name: name.to_string(),
            candidates,
        },
    })
}

// ---------------------------------------------------------------------------
// Encoder
// ---------------------------------------------------------------------------

struct Encoder<'a> {
    schema: &'a ResolvedSchema,
    opts: &'a EncoderOptions,
    builder: FlatBuilder,
}

/// A scalar as it is stored.
#[derive(Clone, Copy)]
struct Scalar {
    bytes: [u8; 8],
    length: usize,
}

impl Scalar {
    fn new<const N: usize>(value: [u8; N]) -> Self {
        let mut bytes = [0; 8];
        bytes[..N].copy_from_slice(&value);
        Self { bytes, length: N }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.bytes[..self.length]
    }
}

/// A field of a table whose children are written, but which is not yet itself.
enum Stored {
    Scalar(Scalar),
    Struct { bytes: Vec<u8>, alignment: usize },
    Offset(Position),
    Offset64(Position),
}

impl Stored {
    /// Fields are ordered by this size. For structs it is not the real one.
    fn size_class(&self, field: &ResolvedField) -> usize {
        match self {
            Self::Scalar(scalar) => scalar.length,
            Self::Offset64(_) if field.type_.base_type == BaseType::BASE_TYPE_VECTOR64 => 8,
            Self::Struct { .. } | Self::Offset(_) | Self::Offset64(_) => 4,
        }
    }
}

impl<'a> Encoder<'a> {
    fn new(schema: &'a ResolvedSchema, opts: &'a EncoderOptions) -> Self {
        Self {
            schema,
            opts,
            builder: FlatBuilder::new(),
        }
    }

    fn encode(mut self, json: &Value, root: usize) -> Result<Vec<u8>, JsonError> {
        let root = self.encode_table(json, root, 0)?;
        let identifier = self.schema.file_ident.as_ref().map(|text| {
            let mut identifier = [0; 4];
            identifier
                .iter_mut()
                .zip(text.bytes())
                .for_each(|(slot, byte)| *slot = byte);
            identifier
        });
        Ok(self
            .builder
            .finish(root, identifier, self.opts.size_prefixed)?)
    }

    // -------------------------------------------------------------------
    // Schema lookup helpers
    // -------------------------------------------------------------------

    fn get_object(&self, idx: usize) -> Result<&'a ResolvedObject, JsonError> {
        self.schema
            .objects
            .get(idx)
            .ok_or(JsonError::ObjectIndexOutOfRange {
                index: idx,
                count: self.schema.objects.len(),
            })
    }

    fn get_enum(&self, idx: usize) -> Result<&'a ResolvedEnum, JsonError> {
        self.schema
            .enums
            .get(idx)
            .ok_or(JsonError::EnumIndexOutOfRange {
                index: idx,
                count: self.schema.enums.len(),
            })
    }

    // -------------------------------------------------------------------
    // Table encoding
    // -------------------------------------------------------------------

    fn encode_table(
        &mut self,
        json: &Value,
        obj_idx: usize,
        depth: usize,
    ) -> Result<Position, JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::MaxDepthExceeded { max: MAX_DEPTH });
        }

        let obj = self.get_object(obj_idx)?;
        let json_obj = json.as_object().ok_or_else(|| JsonError::ExpectedObject {
            type_name: obj.name.clone(),
            actual: json_type_name(json),
        })?;
        let hashed_obj = hash_string_values(json_obj, &obj.fields)?;
        let json_obj = hashed_obj.as_ref().unwrap_or(json_obj);

        for field in obj.fields.iter().filter(|field| field.must_be_present()) {
            if json_obj.get(&field.name).is_none_or(Value::is_null) {
                return Err(JsonError::MissingRequiredField {
                    type_name: obj.name.clone(),
                    field_name: field.name.clone(),
                });
            }
        }

        // The children are written first, in the order of the JSON.
        let mut stored = Vec::new();
        for (key, value) in json_obj {
            let Some(field) = obj.fields.iter().find(|field| field.name == *key) else {
                if self.opts.unknown_json || is_marked(key) {
                    continue;
                }
                return Err(JsonError::UnknownField {
                    field_name: key.clone(),
                    type_name: obj.name.clone(),
                });
            };
            if value.is_null() {
                continue;
            }
            if let Some(value) = self.encode_field(value, obj, field, json_obj, depth)? {
                stored.push((field, value));
            }
        }

        // Then the fields: the widest first, and backwards as the whole buffer.
        stored.sort_by_key(|(field, _)| std::cmp::Reverse(field.id.unwrap_or(0)));
        if !has_attribute(obj.attributes.as_ref(), "original_order") {
            stored.sort_by_key(|(field, value)| std::cmp::Reverse(value.size_class(field)));
        }
        let mut table = self.builder.start_table();
        for (field, value) in stored {
            match value {
                Stored::Scalar(scalar) => self.builder.push_scalar(scalar.as_bytes()),
                Stored::Struct { bytes, alignment } => {
                    self.builder.align(alignment);
                    self.builder.push_bytes(&bytes);
                }
                Stored::Offset(target) => self.builder.push_offset(target)?,
                Stored::Offset64(target) => self.builder.push_offset64(target),
            }
            let id = field.id.unwrap_or(0) as usize;
            self.builder.track_field(&mut table, id);
        }
        Ok(self.builder.end_table(table)?)
    }

    /// Write what a field refers to. `None` if the field is not to be stored.
    fn encode_field(
        &mut self,
        value: &Value,
        obj: &ResolvedObject,
        field: &ResolvedField,
        json_obj: &Map<String, Value>,
        depth: usize,
    ) -> Result<Option<Stored>, JsonError> {
        let ty = &field.type_;
        let fname = &field.name;
        let type_values = || {
            json_obj
                .get(&format!("{fname}_type"))
                .ok_or_else(|| JsonError::MissingUnionType {
                    field_name: fname.clone(),
                })
        };
        let target = match ty.base_type {
            bt if bt.is_scalar() => {
                let scalar = self.encode_scalar_value(value, bt, ty, fname)?;
                let is_default = !self.opts.force_defaults
                    && !field.is_optional
                    && is_same_scalar(bt, scalar.as_bytes(), default_scalar(field, bt).as_bytes());
                return Ok((!is_default).then_some(Stored::Scalar(scalar)));
            }
            BaseType::BASE_TYPE_STRUCT => {
                let index = require_type_index(ty, fname)?;
                let bytes = self.encode_struct(value, index, depth + 1)?;
                let alignment = self.struct_alignment(index)?;
                return Ok(Some(Stored::Struct { bytes, alignment }));
            }
            BaseType::BASE_TYPE_STRING => {
                let text = &string_bytes(expect_string(value, fname)?);
                if has_attribute(field.attributes.as_ref(), "shared") {
                    self.builder.create_shared_string(text)?
                } else {
                    self.builder.create_string(text)?
                }
            }
            BaseType::BASE_TYPE_TABLE => {
                self.encode_table(value, require_type_index(ty, fname)?, depth + 1)?
            }
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64 => {
                let nested = match value {
                    _ if is_flexbuffer(field) => None,
                    Value::Object(_) => nested_table_index(self.schema, obj, field)?,
                    Value::Array(_)
                        if !self.opts.json_nested_bytes
                            && nested_table_index(self.schema, obj, field)?.is_some() =>
                    {
                        return Err(JsonError::NestedBytes {
                            field_name: fname.clone(),
                        });
                    }
                    _ => None,
                };
                if let Some(table_index) = nested {
                    self.encode_nested(value, table_index, length_size(ty), depth + 1)?
                } else if is_flexbuffer(field) {
                    let bytes = encode_flexbuffer(json_obj, fname)?;
                    self.builder.align_before(bytes.len(), 8);
                    self.builder.create_byte_vector(&bytes, length_size(ty))?
                } else if ty.element_type == Some(BaseType::BASE_TYPE_UNION) {
                    self.encode_union_vector(value, type_values()?, ty, fname, depth + 1)?
                } else {
                    self.encode_vector(value, field, depth + 1)?
                }
            }
            BaseType::BASE_TYPE_UNION => {
                let enum_idx = require_type_index(ty, fname)?;
                let type_name = format!("{fname}_type");
                let discriminant = self.resolve_enum_value(type_values()?, enum_idx, &type_name)?;
                let data =
                    self.encode_union_data(value, enum_idx, discriminant, fname, depth + 1)?;
                let Some(target) = data else {
                    return Ok(None);
                };
                target
            }
            _ => return Ok(None),
        };
        Ok(Some(if field.is_offset_64 {
            Stored::Offset64(target)
        } else {
            Stored::Offset(target)
        }))
    }

    /// Write a complete buffer, without a file identifier, as a byte vector.
    ///
    /// For a `vector64`, `flatc` writes a length of 32 bits here, which no
    /// reader understands. The length written here has the size of the type.
    fn encode_nested(
        &mut self,
        json: &Value,
        table_index: usize,
        length_size: LengthSize,
        depth: usize,
    ) -> Result<Position, JsonError> {
        let mut nested = Encoder::new(self.schema, self.opts);
        let root = nested.encode_table(json, table_index, depth)?;
        let (bytes, alignment) = {
            let builder = nested.builder;
            let alignment = builder.min_align();
            (builder.finish(root, None, false)?, alignment)
        };
        // Its values are aligned only if the buffer itself is.
        self.builder.align_before(bytes.len(), alignment);
        Ok(self.builder.create_byte_vector(&bytes, length_size)?)
    }

    // -------------------------------------------------------------------
    // Scalar encoding
    // -------------------------------------------------------------------

    fn encode_scalar_value(
        &self,
        json_val: &Value,
        bt: BaseType,
        ty: &ResolvedType,
        field_name: impl Display + Copy,
    ) -> Result<Scalar, JsonError> {
        // Check if this is an enum type
        let enum_idx = ty.index;
        if let Some(idx) = enum_idx {
            if (idx as usize) < self.schema.enums.len() {
                if let Value::String(_) = json_val {
                    let val = self.resolve_enum_value(json_val, idx as usize, field_name)?;
                    return self.integer_to_bytes(val, bt, field_name);
                }
            }
        }

        // `flatc` also takes a scalar written as a string, such as "5".
        let from_string = match json_val {
            Value::String(text) => scalar_from_string(text, bt),
            _ => None,
        };
        let json_val = from_string.as_ref().unwrap_or(json_val);

        match bt {
            BaseType::BASE_TYPE_BOOL => {
                let v = match json_val {
                    Value::Bool(b) => *b,
                    Value::Number(_) => {
                        let value: u8 = checked_unsigned(json_val, field_name, bt)?;
                        match value {
                            0 => false,
                            1 => true,
                            _ => return Err(number_out_of_range(field_name, bt, json_val)),
                        }
                    }
                    _ => {
                        return Err(JsonError::ExpectedNumber {
                            field_name: field_name.to_string(),
                            base_type: format!("{bt:?}"),
                            actual: json_type_name(json_val),
                        });
                    }
                };
                Ok(Scalar::new([u8::from(v)]))
            }

            BaseType::BASE_TYPE_BYTE => {
                let v: i8 = checked_signed(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_TYPE => {
                let v: u8 = checked_unsigned(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_SHORT => {
                let v: i16 = checked_signed(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_SHORT => {
                let v: u16 = checked_unsigned(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_INT => {
                let v: i32 = checked_signed(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_INT => {
                let v: u32 = checked_unsigned(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_LONG => {
                let v: i64 = checked_signed(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_LONG => {
                let v: u64 = checked_unsigned(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_FLOAT => {
                let v = json_as_f64(json_val, field_name, bt)? as f32;
                Ok(Scalar::new(v.to_le_bytes()))
            }
            BaseType::BASE_TYPE_DOUBLE => {
                let v = json_as_f64(json_val, field_name, bt)?;
                Ok(Scalar::new(v.to_le_bytes()))
            }

            _ => Ok(Scalar {
                bytes: [0; 8],
                length: bt.scalar_byte_size(),
            }),
        }
    }

    fn integer_to_bytes(
        &self,
        val: i64,
        bt: BaseType,
        field_name: impl Display + Copy,
    ) -> Result<Scalar, JsonError> {
        match bt {
            BaseType::BASE_TYPE_BOOL => Ok(Scalar::new([u8::from(val != 0)])),
            BaseType::BASE_TYPE_BYTE => {
                let value = checked_enum_value::<i8>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_TYPE => {
                let value = checked_enum_value::<u8>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_SHORT => {
                let value = checked_enum_value::<i16>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_SHORT => {
                let value = checked_enum_value::<u16>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_INT => {
                let value = checked_enum_value::<i32>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_U_INT => {
                let value = checked_enum_value::<u32>(val, bt, field_name)?;
                Ok(Scalar::new(value.to_le_bytes()))
            }
            BaseType::BASE_TYPE_LONG => Ok(Scalar::new(val.to_le_bytes())),
            BaseType::BASE_TYPE_U_LONG => {
                // The schema stores ulong values by their bits.
                Ok(Scalar::new(val.to_le_bytes()))
            }
            _ => Err(JsonError::NumberOutOfRange {
                field_name: field_name.to_string(),
                base_type: format!("{bt:?}"),
                value: val.to_string(),
            }),
        }
    }

    // -------------------------------------------------------------------
    // Enum resolution
    // -------------------------------------------------------------------

    fn resolve_enum_value(
        &self,
        json_val: &Value,
        enum_idx: usize,
        field_name: impl Display + Copy,
    ) -> Result<i64, JsonError> {
        let enum_def = self.get_enum(enum_idx)?;
        let enum_name = enum_def.name.clone();

        match json_val {
            // Several names are combined, as in "Red Blue" for `bit_flags`.
            Value::String(names) => names.split(' ').try_fold(0, |bits, name| {
                enum_def
                    .values
                    .iter()
                    .find(|ev| ev.name == name || ev.name.replace('.', "_") == name)
                    .map(|ev| bits | ev.value)
                    .ok_or_else(|| JsonError::UnknownEnumValue {
                        enum_name: enum_name.clone(),
                        value: name.to_string(),
                    })
            }),
            Value::Number(_) => {
                enum_number_as_i64(json_val, enum_def.underlying_type.base_type, field_name)
            }
            _ => Err(JsonError::ExpectedNumber {
                field_name: field_name.to_string(),
                base_type: format!("enum {enum_name}"),
                actual: json_type_name(json_val),
            }),
        }
    }

    // -------------------------------------------------------------------
    // Struct encoding (inline, returns bytes)
    // -------------------------------------------------------------------

    fn struct_alignment(&self, obj_idx: usize) -> Result<usize, JsonError> {
        let alignment = self.get_object(obj_idx)?.min_align.unwrap_or(1);
        Ok(usize::try_from(alignment).unwrap_or(1).max(1))
    }

    /// The bytes of a struct. `flatc` assembles them at the end of the buffer,
    /// which leaves the padding behind.
    fn encode_struct(
        &mut self,
        json_val: &Value,
        obj_idx: usize,
        depth: usize,
    ) -> Result<Vec<u8>, JsonError> {
        self.builder.align(self.struct_alignment(obj_idx)?);
        self.struct_bytes(json_val, obj_idx, depth)
    }

    fn struct_bytes(
        &self,
        json_val: &Value,
        obj_idx: usize,
        depth: usize,
    ) -> Result<Vec<u8>, JsonError> {
        let mut bytes = vec![0; self.struct_size(obj_idx)?];
        self.write_struct(json_val, obj_idx, depth, &mut bytes)?;
        Ok(bytes)
    }

    fn struct_size(&self, obj_idx: usize) -> Result<usize, JsonError> {
        let size = self.get_object(obj_idx)?.byte_size.unwrap_or(0);
        Ok(usize::try_from(size).unwrap_or(0))
    }

    /// Write a struct into `output`, which has its size.
    fn write_struct(
        &self,
        json_val: &Value,
        obj_idx: usize,
        depth: usize,
        output: &mut [u8],
    ) -> Result<(), JsonError> {
        if depth > MAX_DEPTH {
            return Err(JsonError::MaxDepthExceeded { max: MAX_DEPTH });
        }
        let obj = self.get_object(obj_idx)?;
        let json_obj = json_val
            .as_object()
            .ok_or_else(|| JsonError::ExpectedObject {
                type_name: obj.name.clone(),
                actual: json_type_name(json_val),
            })?;
        for field in &obj.fields {
            let fname = &field.name;
            let ty = &field.type_;
            let value = json_obj
                .get(fname)
                .ok_or_else(|| JsonError::MissingStructField {
                    field_name: fname.clone(),
                })?;
            let output = &mut output[field.offset.unwrap_or(0) as usize..];
            match ty.base_type {
                BaseType::BASE_TYPE_STRUCT => {
                    let index = require_type_index(ty, fname)?;
                    let size = self.struct_size(index)?;
                    self.write_struct(value, index, depth + 1, &mut output[..size])?;
                }
                BaseType::BASE_TYPE_ARRAY => {
                    self.write_fixed_array(value, ty, fname, depth + 1, output)?;
                }
                bt => {
                    let scalar = self.encode_scalar_value(value, bt, ty, fname)?;
                    output[..scalar.length].copy_from_slice(scalar.as_bytes());
                }
            }
        }
        Ok(())
    }

    fn fixed_array_bytes(
        &self,
        json_val: &Value,
        ty: &ResolvedType,
        field_name: &str,
        depth: usize,
    ) -> Result<Vec<u8>, JsonError> {
        let length = ty.fixed_length.unwrap_or(0) as usize;
        let mut bytes = vec![0; length * self.array_element_size(ty)?];
        self.write_fixed_array(json_val, ty, field_name, depth, &mut bytes)?;
        Ok(bytes)
    }

    fn array_element_size(&self, ty: &ResolvedType) -> Result<usize, JsonError> {
        match ty.element_type {
            Some(BaseType::BASE_TYPE_STRUCT) => {
                self.struct_size(require_type_index(ty, "array element")?)
            }
            element => Ok(element.map_or(1, BaseType::scalar_byte_size)),
        }
    }

    /// Write an array to the start of `output`.
    fn write_fixed_array(
        &self,
        json_val: &Value,
        ty: &ResolvedType,
        field_name: &str,
        depth: usize,
        output: &mut [u8],
    ) -> Result<(), JsonError> {
        let values = expect_array(json_val, field_name)?;
        let expected = ty.fixed_length.unwrap_or(0) as usize;
        if values.len() != expected {
            return Err(JsonError::FixedArrayLength {
                field_name: field_name.to_string(),
                expected,
                actual: values.len(),
            });
        }
        let element = ty.element_type.unwrap_or(BaseType::BASE_TYPE_U_BYTE);
        let size = self.array_element_size(ty)?.max(1);
        for (index, (value, output)) in values.iter().zip(output.chunks_mut(size)).enumerate() {
            if element == BaseType::BASE_TYPE_STRUCT {
                let object_index = require_type_index(ty, field_name)?;
                self.write_struct(value, object_index, depth + 1, output)?;
            } else {
                let name = format_args!("{field_name}[{index}]");
                let scalar = self.encode_scalar_value(value, element, ty, name)?;
                output.copy_from_slice(scalar.as_bytes());
            }
        }
        Ok(())
    }

    // -------------------------------------------------------------------
    // Vector encoding
    // -------------------------------------------------------------------

    fn encode_vector(
        &mut self,
        json_val: &Value,
        field: &ResolvedField,
        depth: usize,
    ) -> Result<Position, JsonError> {
        let field_name = &field.name;
        let ty = &field.type_;
        let arr = expect_array(json_val, field_name)?;
        let elem_bt = ty.element_type.unwrap_or(BaseType::BASE_TYPE_U_BYTE);
        let length_size = length_size(ty);

        // The elements as bytes, or where they are if the vector has offsets.
        let mut inline = Vec::new();
        let mut targets = Vec::new();
        let mut alignment = 4;
        match elem_bt {
            bt if bt.is_scalar() => {
                alignment = bt.scalar_byte_size();
                for (i, elem) in arr.iter().enumerate() {
                    let elem_name = format_args!("{field_name}[{i}]");
                    let scalar = self.encode_scalar_value(elem, bt, ty, elem_name)?;
                    inline.extend_from_slice(scalar.as_bytes());
                }
            }
            BaseType::BASE_TYPE_STRUCT => {
                let index = require_type_index(ty, field_name)?;
                alignment = self.struct_alignment(index)?;
                let size = self.struct_size(index)?;
                inline.resize(arr.len() * size, 0);
                // `flatc` assembles each at the end of the buffer.
                if !arr.is_empty() {
                    self.builder.align(alignment);
                }
                for (output, elem) in inline.chunks_mut(size.max(1)).zip(arr) {
                    self.write_struct(elem, index, depth + 1, output)?;
                }
                if self.key_field(index)?.is_some() {
                    let elements = std::mem::take(&mut inline);
                    for i in self.key_order(arr, index)? {
                        inline.extend_from_slice(&elements[i * size..][..size]);
                    }
                }
            }
            BaseType::BASE_TYPE_STRING => {
                for (i, elem) in arr.iter().enumerate() {
                    let text = expect_string(elem, format_args!("{field_name}[{i}]"))?;
                    targets.push(self.builder.create_string(string_bytes(text))?);
                }
            }
            BaseType::BASE_TYPE_TABLE => {
                let index = require_type_index(ty, field_name)?;
                let mut elements = Vec::with_capacity(arr.len());
                for elem in arr {
                    elements.push(self.encode_table(elem, index, depth + 1)?);
                }
                let order = self.key_order(arr, index)?;
                targets.extend(order.into_iter().map(|i| elements[i]));
            }
            other => {
                return Err(JsonError::UnsupportedElement {
                    field_name: field_name.clone(),
                    base_type: format!("{other:?}"),
                })
            }
        }

        let length = inline.len() + 4 * targets.len();
        if let Some(forced) = forced_alignment(field)? {
            self.builder.align_before(length, forced);
        }
        self.builder.start_vector(length, alignment, length_size);
        self.builder.push_bytes(&inline);
        for target in targets.iter().rev() {
            self.builder.push_offset(*target)?;
        }
        Ok(self.builder.end_vector(arr.len(), length_size)?)
    }

    fn key_field(&self, obj_idx: usize) -> Result<Option<&'a ResolvedField>, JsonError> {
        let mut fields = self.get_object(obj_idx)?.fields.iter();
        Ok(fields.find(|field| field.is_key))
    }

    /// The order of the elements by their key field, which lookups rely on, or
    /// the given order if the element type has no key.
    fn key_order(&self, elements: &[Value], obj_idx: usize) -> Result<Vec<usize>, JsonError> {
        let Some(key) = self.key_field(obj_idx)? else {
            return Ok((0..elements.len()).collect());
        };
        let bt = key.type_.base_type;
        let mut keyed = Vec::with_capacity(elements.len());
        for (i, element) in elements.iter().enumerate() {
            let value = element.get(&key.name).filter(|value| !value.is_null());
            let bytes = match value {
                Some(Value::String(text)) if bt == BaseType::BASE_TYPE_STRING => {
                    string_bytes(text).into_owned()
                }
                Some(value) if bt.is_scalar() => {
                    let scalar = self.encode_scalar_value(value, bt, &key.type_, &key.name)?;
                    scalar.as_bytes().to_vec()
                }
                Some(value) if bt == BaseType::BASE_TYPE_STRUCT => {
                    let index = require_type_index(&key.type_, &key.name)?;
                    self.struct_bytes(value, index, 0)?
                }
                Some(value) if bt == BaseType::BASE_TYPE_ARRAY => {
                    self.fixed_array_bytes(value, &key.type_, &key.name, 0)?
                }
                // Encoding the element reports a key that has the wrong type.
                _ => default_scalar(key, bt).as_bytes().to_vec(),
            };
            keyed.push((bytes, i));
        }
        keyed.sort_by(|(a, _), (b, _)| self.compare_keys(&key.type_, a, b));
        Ok(keyed.into_iter().map(|(_, i)| i).collect())
    }

    /// Order two keys as the generated C++ code does: structs by their fields
    /// and arrays by their elements.
    ///
    /// `flatc` itself can only order scalars and strings here, and leaves other
    /// keys in an order in which lookups fail.
    fn compare_keys(&self, ty: &ResolvedType, a: &[u8], b: &[u8]) -> Ordering {
        let index = ty.index.and_then(|index| usize::try_from(index).ok());
        let struct_def = index.and_then(|index| self.schema.objects.get(index));
        match ty.base_type {
            BaseType::BASE_TYPE_STRUCT => {
                let fields = struct_def.map_or(&[][..], |def| &def.fields);
                let mut orders = fields.iter().map(|field| {
                    let start = field.offset.unwrap_or(0) as usize;
                    let a = a.get(start..).unwrap_or(&[]);
                    let b = b.get(start..).unwrap_or(&[]);
                    self.compare_keys(&field.type_, a, b)
                });
                orders
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            }
            BaseType::BASE_TYPE_ARRAY => {
                let element = ResolvedType {
                    base_type: ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE),
                    element_type: None,
                    ..*ty
                };
                let size = match element.base_type {
                    BaseType::BASE_TYPE_STRUCT => struct_def
                        .and_then(|def| usize::try_from(def.byte_size?).ok())
                        .unwrap_or(0),
                    scalar => scalar.scalar_byte_size(),
                };
                let length = (ty.fixed_length.unwrap_or(0) as usize) * size.max(1);
                let (a, b) = (&a[..length.min(a.len())], &b[..length.min(b.len())]);
                let mut orders = a
                    .chunks(size.max(1))
                    .zip(b.chunks(size.max(1)))
                    .map(|(a, b)| self.compare_keys(&element, a, b));
                orders
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            }
            BaseType::BASE_TYPE_STRING => a.cmp(b),
            scalar => {
                let size = scalar.scalar_byte_size();
                compare_scalars(scalar, &a[..size.min(a.len())], &b[..size.min(b.len())])
            }
        }
    }

    fn encode_union_vector(
        &mut self,
        json_val: &Value,
        type_values: &Value,
        ty: &ResolvedType,
        field_name: impl Display + Copy,
        depth: usize,
    ) -> Result<Position, JsonError> {
        let values = expect_array(json_val, field_name)?;
        let discriminants = expect_array(type_values, format_args!("{field_name}_type"))?;
        if values.len() != discriminants.len() {
            return Err(JsonError::UnionVectorLengthMismatch {
                field_name: field_name.to_string(),
                type_count: discriminants.len(),
                value_count: values.len(),
            });
        }

        let enum_index = require_type_index(ty, field_name)?;
        let mut targets = Vec::with_capacity(values.len());
        for (index, (value, discriminant)) in values.iter().zip(discriminants).enumerate() {
            let type_name = format_args!("{field_name}_type[{index}]");
            let discriminant = self.resolve_enum_value(discriminant, enum_index, type_name)?;
            let target =
                self.encode_union_data(value, enum_index, discriminant, field_name, depth + 1)?;
            targets.push(target);
        }

        let length = 4 * targets.len();
        self.builder.start_vector(length, 4, LengthSize::Four);
        for target in targets.iter().rev() {
            match target {
                Some(target) => self.builder.push_offset(*target)?,
                None => self.builder.push_scalar(&[0; 4]),
            }
        }
        Ok(self.builder.end_vector(targets.len(), LengthSize::Four)?)
    }

    // -------------------------------------------------------------------
    // Union data encoding
    // -------------------------------------------------------------------

    /// Write the value of a union, unless its type is `NONE`.
    fn encode_union_data(
        &mut self,
        json_val: &Value,
        enum_idx: usize,
        discriminant: i64,
        field_name: impl Display + Copy,
        depth: usize,
    ) -> Result<Option<Position>, JsonError> {
        if discriminant == 0 {
            return Ok(None);
        }
        let enum_def = self.get_enum(enum_idx)?;
        let variant = enum_def.values.iter().find(|v| v.value == discriminant);
        let union_type = variant
            .and_then(|variant| variant.union_type.as_ref())
            .ok_or_else(|| JsonError::UnknownEnumValue {
                enum_name: enum_def.name.clone(),
                value: discriminant.to_string(),
            })?;

        match union_type.base_type {
            BaseType::BASE_TYPE_TABLE => {
                let inner_idx = require_type_index(union_type, "union variant")?;
                self.encode_table(json_val, inner_idx, depth).map(Some)
            }
            BaseType::BASE_TYPE_STRUCT => {
                let inner_idx = require_type_index(union_type, "union variant")?;
                let bytes = self.encode_struct(json_val, inner_idx, depth + 1)?;
                self.builder.push_bytes(&bytes);
                Ok(Some(self.builder.position()))
            }
            BaseType::BASE_TYPE_STRING => {
                let text = expect_string(json_val, field_name)?;
                Ok(Some(self.builder.create_string(string_bytes(text))?))
            }
            _ => Ok(None),
        }
    }
}

// ---------------------------------------------------------------------------
// Helper functions
// ---------------------------------------------------------------------------

fn has_attribute(attributes: Option<&Attributes>, name: &str) -> bool {
    attributes.is_some_and(|attributes| {
        let mut entries = attributes.entries.iter();
        entries.any(|entry| entry.key.as_deref() == Some(name))
    })
}

/// The alignment that the attribute `force_align` demands of a vector.
fn forced_alignment(field: &ResolvedField) -> Result<Option<usize>, JsonError> {
    let attributes = field.attributes.as_ref();
    let Some(text) = attributes.and_then(|a| a.get("force_align")) else {
        return Ok(None);
    };
    match text.trim_matches('"').parse::<usize>() {
        Ok(alignment) if alignment.is_power_of_two() => Ok(Some(alignment)),
        _ => Err(JsonError::InvalidAlignment {
            field_name: field.name.clone(),
            alignment: text.to_string(),
        }),
    }
}

fn length_size(ty: &ResolvedType) -> LengthSize {
    if ty.base_type == BaseType::BASE_TYPE_VECTOR64 {
        LengthSize::Eight
    } else {
        LengthSize::Four
    }
}

fn expect_string(value: &Value, field_name: impl Display + Copy) -> Result<&str, JsonError> {
    value.as_str().ok_or_else(|| JsonError::ExpectedString {
        field_name: field_name.to_string(),
        actual: json_type_name(value),
    })
}

fn expect_array(value: &Value, field_name: impl Display + Copy) -> Result<&Vec<Value>, JsonError> {
    value.as_array().ok_or_else(|| JsonError::ExpectedArray {
        field_name: field_name.to_string(),
        actual: json_type_name(value),
    })
}

/// Replace the strings given for fields with a `hash` attribute by their hash.
/// `None` if there are none.
fn hash_string_values(
    object: &Map<String, Value>,
    fields: &[ResolvedField],
) -> Result<Option<Map<String, Value>>, JsonError> {
    let mut hashed: Option<Map<String, Value>> = None;
    for field in fields {
        let algorithm = field
            .attributes
            .iter()
            .flat_map(|a| &a.entries)
            .find(|entry| entry.key.as_deref() == Some("hash"));
        let (Some(algorithm), Some(value)) = (algorithm, object.get(&field.name)) else {
            continue;
        };
        let algorithm = algorithm.value.as_deref().unwrap_or("").trim_matches('"');
        let value = match value {
            Value::String(text) => hash_string(text, algorithm, field, field.type_.base_type)?,
            Value::Array(values) => {
                let bt = field.type_.element_type.unwrap_or(field.type_.base_type);
                let hash = |value: &Value| match value {
                    Value::String(text) => hash_string(text, algorithm, field, bt),
                    other => Ok(other.clone()),
                };
                Value::Array(values.iter().map(hash).collect::<Result<_, _>>()?)
            }
            _ => continue,
        };
        hashed
            .get_or_insert_with(|| object.clone())
            .insert(field.name.clone(), value);
    }
    Ok(hashed)
}

fn hash_string(
    text: &str,
    algorithm: &str,
    field: &ResolvedField,
    bt: BaseType,
) -> Result<Value, JsonError> {
    let unknown = || JsonError::UnknownHash {
        field_name: field.name.clone(),
        algorithm: algorithm.to_string(),
        base_type: format!("{bt:?}"),
    };
    let (xor_first, bits) = match algorithm.split_once('_').ok_or_else(unknown)? {
        ("fnv1", bits) => (false, bits),
        ("fnv1a", bits) => (true, bits),
        _ => return Err(unknown()),
    };
    // 16-bit hashes are 32-bit hashes folded in two.
    let (mut hash, prime, mask) = match bits {
        "16" | "32" => (0x811C_9DC5_u64, 0x0100_0193_u64, u64::from(u32::MAX)),
        "64" => (0xcbf2_9ce4_8422_2645, 0x0000_0100_0000_01b3, u64::MAX),
        _ => return Err(unknown()),
    };
    for &byte in string_bytes(text).iter() {
        if xor_first {
            hash = (hash ^ u64::from(byte)).wrapping_mul(prime) & mask;
        } else {
            hash = (hash.wrapping_mul(prime) & mask) ^ u64::from(byte);
        }
    }
    Ok(match (bits, bt) {
        ("16", BaseType::BASE_TYPE_U_SHORT) => ((hash >> 16) as u16 ^ hash as u16).into(),
        ("16", BaseType::BASE_TYPE_SHORT) => (((hash >> 16) as u16 ^ hash as u16) as i16).into(),
        ("32", BaseType::BASE_TYPE_U_INT) => (hash as u32).into(),
        ("32", BaseType::BASE_TYPE_INT) => (hash as u32 as i32).into(),
        ("64", BaseType::BASE_TYPE_U_LONG) => hash.into(),
        ("64", BaseType::BASE_TYPE_LONG) => (hash as i64).into(),
        _ => return Err(unknown()),
    })
}

/// The scalar written in a string, if it is a number or a bool.
fn scalar_from_string(text: &str, bt: BaseType) -> Option<Value> {
    let is_float = matches!(bt, BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE);
    match text.trim() {
        // In a float, hexadecimal needs an exponent.
        number if is_float && number.contains(['x', 'X']) && !number.contains(['p', 'P']) => None,
        "true" => Some(Value::Bool(true)),
        "false" => Some(Value::Bool(false)),
        number => serde_json::from_str(&number_literal(number)?).ok(),
    }
}

/// Whether a value stored as `a` equals `b`: also 0.0 and -0.0, but never NaN.
fn is_same_scalar(bt: BaseType, a: &[u8], b: &[u8]) -> bool {
    if matches!(bt, BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE) {
        return float_from_bytes(a) == float_from_bytes(b);
    }
    a == b
}

/// A stored `float` or `double`.
fn float_from_bytes(bytes: &[u8]) -> f64 {
    let mut wide = [0; 8];
    wide[..bytes.len()].copy_from_slice(bytes);
    match <[u8; 4]>::try_from(bytes) {
        Ok(single) => f64::from(f32::from_le_bytes(single)),
        Err(_) => f64::from_le_bytes(wide),
    }
}

/// Order two scalars of type `bt`, given as they are stored in a buffer.
fn compare_scalars(bt: BaseType, a: &[u8], b: &[u8]) -> Ordering {
    // Little endian bytes of at most 8, extended by `fill`.
    let extend = |bytes: &[u8], fill: u8| {
        let mut wide = [fill; 8];
        wide[..bytes.len()].copy_from_slice(bytes);
        wide
    };
    let signed = |bytes: &[u8]| {
        let is_negative = bytes.last().is_some_and(|byte| byte & 0x80 != 0);
        i64::from_le_bytes(extend(bytes, if is_negative { 0xFF } else { 0 }))
    };
    match bt {
        BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE => float_from_bytes(a)
            .partial_cmp(&float_from_bytes(b))
            .unwrap_or(Ordering::Equal),
        BaseType::BASE_TYPE_BYTE
        | BaseType::BASE_TYPE_SHORT
        | BaseType::BASE_TYPE_INT
        | BaseType::BASE_TYPE_LONG => signed(a).cmp(&signed(b)),
        _ => u64::from_le_bytes(extend(a, 0)).cmp(&u64::from_le_bytes(extend(b, 0))),
    }
}

/// Extract a non-negative type index from a `ResolvedType`, or return a `JsonError`.
fn require_type_index(ty: &ResolvedType, context: impl Display) -> Result<usize, JsonError> {
    ty.index
        .filter(|&i| i >= 0)
        .map(|i| i as usize)
        .ok_or_else(|| JsonError::MissingTypeIndex {
            context: context.to_string(),
        })
}

#[derive(Debug, Clone, Copy)]
struct ExactInteger {
    negative: bool,
    magnitude: u128,
}

fn number_out_of_range(field_name: impl Display + Copy, bt: BaseType, value: &Value) -> JsonError {
    JsonError::NumberOutOfRange {
        field_name: field_name.to_string(),
        base_type: format!("{bt:?}"),
        value: value.to_string(),
    }
}

fn number_text_out_of_range(
    field_name: impl Display + Copy,
    bt: BaseType,
    value: impl ToString,
) -> JsonError {
    JsonError::NumberOutOfRange {
        field_name: field_name.to_string(),
        base_type: format!("{bt:?}"),
        value: value.to_string(),
    }
}

fn checked_signed<T>(
    v: &Value,
    field_name: impl Display + Copy,
    bt: BaseType,
) -> Result<T, JsonError>
where
    T: TryFrom<i64>,
{
    let value = json_as_i64(v, field_name, bt)?;
    T::try_from(value).map_err(|_| number_out_of_range(field_name, bt, v))
}

fn checked_unsigned<T>(
    v: &Value,
    field_name: impl Display + Copy,
    bt: BaseType,
) -> Result<T, JsonError>
where
    T: TryFrom<u64>,
{
    let value = json_as_u64(v, field_name, bt)?;
    T::try_from(value).map_err(|_| number_out_of_range(field_name, bt, v))
}

fn checked_enum_value<T>(
    val: i64,
    bt: BaseType,
    field_name: impl Display + Copy,
) -> Result<T, JsonError>
where
    T: TryFrom<i64>,
{
    T::try_from(val).map_err(|_| number_text_out_of_range(field_name, bt, val))
}

fn enum_number_as_i64(
    value: &Value,
    bt: BaseType,
    field_name: impl Display + Copy,
) -> Result<i64, JsonError> {
    match bt {
        BaseType::BASE_TYPE_BYTE => checked_signed::<i8>(value, field_name, bt).map(i64::from),
        BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_TYPE => {
            checked_unsigned::<u8>(value, field_name, bt).map(i64::from)
        }
        BaseType::BASE_TYPE_SHORT => checked_signed::<i16>(value, field_name, bt).map(i64::from),
        BaseType::BASE_TYPE_U_SHORT => {
            checked_unsigned::<u16>(value, field_name, bt).map(i64::from)
        }
        BaseType::BASE_TYPE_INT => checked_signed::<i32>(value, field_name, bt).map(i64::from),
        BaseType::BASE_TYPE_U_INT => checked_unsigned::<u32>(value, field_name, bt).map(i64::from),
        BaseType::BASE_TYPE_LONG => checked_signed::<i64>(value, field_name, bt),
        BaseType::BASE_TYPE_U_LONG => {
            checked_unsigned::<u64>(value, field_name, bt).map(|value| value as i64)
        }
        _ => Err(number_out_of_range(field_name, bt, value)),
    }
}

fn json_as_i64(v: &Value, field_name: impl Display + Copy, bt: BaseType) -> Result<i64, JsonError> {
    match v {
        Value::Number(n) => exact_integer(n)
            .and_then(exact_integer_as_i64)
            .ok_or_else(|| number_out_of_range(field_name, bt, v)),
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        _ => Err(JsonError::ExpectedNumber {
            field_name: field_name.to_string(),
            base_type: format!("{bt:?}"),
            actual: json_type_name(v),
        }),
    }
}

fn json_as_u64(v: &Value, field_name: impl Display + Copy, bt: BaseType) -> Result<u64, JsonError> {
    match v {
        Value::Number(n) => exact_integer(n)
            .and_then(exact_integer_as_u64)
            .ok_or_else(|| number_out_of_range(field_name, bt, v)),
        Value::Bool(b) => Ok(if *b { 1 } else { 0 }),
        _ => Err(JsonError::ExpectedNumber {
            field_name: field_name.to_string(),
            base_type: format!("{bt:?}"),
            actual: json_type_name(v),
        }),
    }
}

fn exact_integer(number: &Number) -> Option<ExactInteger> {
    if let Some(value) = number.as_i64() {
        return Some(ExactInteger {
            negative: value.is_negative(),
            magnitude: u128::from(value.unsigned_abs()),
        });
    }
    if let Some(value) = number.as_u64() {
        return Some(ExactInteger {
            negative: false,
            magnitude: u128::from(value),
        });
    }

    const MAX_SAFE_F64_INTEGER: f64 = 9_007_199_254_740_991.0;
    let float = number.as_f64()?;
    if !float.is_finite() || float.abs() > MAX_SAFE_F64_INTEGER {
        return None;
    }

    parse_exact_integer(&number.to_string())
}

fn parse_exact_integer(text: &str) -> Option<ExactInteger> {
    let (mantissa, exponent) = match text.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().ok()?),
        None => (text, 0),
    };
    let (negative, unsigned_mantissa) = match mantissa.strip_prefix('-') {
        Some(value) => (true, value),
        None => (false, mantissa.strip_prefix('+').unwrap_or(mantissa)),
    };
    let (whole, fraction) = match unsigned_mantissa.split_once('.') {
        Some(parts) => parts,
        None => (unsigned_mantissa, ""),
    };
    if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if !fraction.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some(ExactInteger {
            negative: false,
            magnitude: 0,
        });
    }

    let mut magnitude = digits.parse::<u128>().ok()?;
    let fractional_digits = i32::try_from(fraction.len()).ok()?;
    let scale = exponent.checked_sub(fractional_digits)?;
    if scale >= 0 {
        magnitude = magnitude.checked_mul(10u128.checked_pow(scale.unsigned_abs())?)?;
    } else {
        let divisor = 10u128.checked_pow(scale.unsigned_abs())?;
        if !magnitude.is_multiple_of(divisor) {
            return None;
        }
        magnitude /= divisor;
    }

    Some(ExactInteger {
        negative,
        magnitude,
    })
}

fn exact_integer_as_i64(value: ExactInteger) -> Option<i64> {
    if value.negative {
        const I64_MIN_MAGNITUDE: u128 = 1u128 << 63;
        if value.magnitude == I64_MIN_MAGNITUDE {
            Some(i64::MIN)
        } else {
            i64::try_from(value.magnitude).ok()?.checked_neg()
        }
    } else {
        i64::try_from(value.magnitude).ok()
    }
}

fn exact_integer_as_u64(value: ExactInteger) -> Option<u64> {
    if value.negative && value.magnitude != 0 {
        return None;
    }
    u64::try_from(value.magnitude).ok()
}

fn json_as_f64(v: &Value, field_name: impl Display + Copy, bt: BaseType) -> Result<f64, JsonError> {
    match v {
        Value::Number(n) => n.as_f64().ok_or_else(|| JsonError::NumberOutOfRange {
            field_name: field_name.to_string(),
            base_type: format!("{bt:?}"),
            value: n.to_string(),
        }),
        Value::Bool(b) => Ok(if *b { 1.0 } else { 0.0 }),
        Value::String(value) if matches!(value.as_str(), "nan" | "+nan" | "-nan") => Ok(f64::NAN),
        Value::String(value) if matches!(value.as_str(), "inf" | "+inf") => Ok(f64::INFINITY),
        Value::String(value) if value == "-inf" => Ok(f64::NEG_INFINITY),
        _ => Err(JsonError::ExpectedNumber {
            field_name: field_name.to_string(),
            base_type: format!("{bt:?}"),
            actual: json_type_name(v),
        }),
    }
}

fn default_scalar(field: &ResolvedField, bt: BaseType) -> Scalar {
    let integer = field.default_integer.unwrap_or(0);
    let real = field.default_real.unwrap_or(0.0);
    match bt {
        BaseType::BASE_TYPE_BOOL | BaseType::BASE_TYPE_BYTE => Scalar::new([integer as u8]),
        BaseType::BASE_TYPE_U_BYTE | BaseType::BASE_TYPE_U_TYPE => Scalar::new([integer as u8]),
        BaseType::BASE_TYPE_SHORT => Scalar::new((integer as i16).to_le_bytes()),
        BaseType::BASE_TYPE_U_SHORT => Scalar::new((integer as u16).to_le_bytes()),
        BaseType::BASE_TYPE_INT => Scalar::new((integer as i32).to_le_bytes()),
        BaseType::BASE_TYPE_U_INT => Scalar::new((integer as u32).to_le_bytes()),
        BaseType::BASE_TYPE_LONG => Scalar::new(integer.to_le_bytes()),
        BaseType::BASE_TYPE_U_LONG => Scalar::new((integer as u64).to_le_bytes()),
        BaseType::BASE_TYPE_FLOAT => Scalar::new((real as f32).to_le_bytes()),
        BaseType::BASE_TYPE_DOUBLE => Scalar::new(real.to_le_bytes()),
        _ => Scalar::new([]),
    }
}
