//! `GenText`: JSON for a buffer of which only the address is known.

use std::collections::HashSet;

use flatc_rs_compiler::json::{
    format_json_with_layout, object_to_json, JsonError, JsonLayout, JsonOptions, JsonTextOptions,
};
use flatc_rs_compiler::schema::resolved::{
    ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use flatc_rs_compiler::schema::BaseType;

use crate::ffi::Options;
use crate::raw_table::{bytes, follow, read, read_u32, RawTable};

/// The JSON of the table or struct at `address`, or why there is none.
///
/// # Safety
///
/// There must be a valid object at `address` with the type that has the index
/// `object` in `schema`.
pub unsafe fn object_text(
    address: *const u8,
    schema: &ResolvedSchema,
    object: usize,
    options: &Options,
) -> Result<String, String> {
    let mut extent = Extent {
        schema,
        start: address,
        end: address,
        seen: HashSet::new(),
    };
    // SAFETY: as promised by the caller.
    unsafe { extent.add_object(address, object) };
    let size = extent.end as usize - extent.start as usize;
    // SAFETY: a buffer is one allocation, and all that the object refers to is
    // in the same one. So the bytes in between can be read as well.
    let buffer = unsafe { std::slice::from_raw_parts(extent.start, size) };
    let offset = address as usize - extent.start as usize;

    let json_options = JsonOptions {
        strict_json: options.strict_json,
        output_defaults: options.output_default_scalars_in_json,
        output_enum_identifiers: options.output_enum_identifiers,
        max_vector_elements: usize::MAX,
        allow_non_utf8: options.allow_non_utf8,
        verbatim_flexbuffers: true,
        bare_non_finite: true,
        mark_groups: options.protobuf_ascii_alike,
        ..JsonOptions::default()
    };
    let value =
        object_to_json(buffer, offset, schema, object, &json_options).map_err(
            |error| match error {
                JsonError::InvalidUtf8 { .. } => "string contains non-utf8 bytes".to_string(),
                JsonError::UnknownUnionType { .. } => "unknown enum value".to_string(),
                error => error.to_string(),
            },
        )?;
    let text_options = JsonTextOptions {
        strict: options.strict_json,
        natural_utf8: options.natural_utf8,
        allow_non_utf8: options.allow_non_utf8,
        ..JsonTextOptions::default()
    };
    let layout = JsonLayout {
        indent: usize::try_from(options.indent_step).ok(),
        break_empty: true,
        protobuf_ascii: options.protobuf_ascii_alike,
    };
    let mut text = format_json_with_layout(&value, &text_options, &layout)?;
    if layout.indent.is_some() {
        text.push('\n');
    }
    Ok(text)
}

/// The range of addresses that belongs to an object.
struct Extent<'a> {
    schema: &'a ResolvedSchema,
    start: *const u8,
    end: *const u8,
    /// Tables can be shared.
    seen: HashSet<(*const u8, usize)>,
}

fn index(ty: &ResolvedType) -> usize {
    ty.index
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(usize::MAX)
}

/// The methods are only called for what a valid object refers to.
impl<'a> Extent<'a> {
    fn add(&mut self, address: *const u8, size: usize) {
        self.start = self.start.min(address);
        self.end = self.end.max(address.wrapping_add(size));
    }

    /// The size of a value inside of a table, struct or vector.
    fn inline_size(&self, base_type: BaseType, ty: &ResolvedType) -> usize {
        match base_type {
            BaseType::BASE_TYPE_STRUCT => {
                let object = self.schema.objects.get(index(ty));
                let size = object.and_then(|object| object.byte_size);
                size.and_then(|size| usize::try_from(size).ok())
                    .unwrap_or(0)
            }
            BaseType::BASE_TYPE_ARRAY => {
                let length = ty.fixed_length.unwrap_or(0) as usize;
                length * self.inline_size(ty.element_type_or_none(), ty)
            }
            BaseType::BASE_TYPE_VECTOR64 => 8,
            _ if base_type.is_scalar() => base_type.scalar_byte_size(),
            _ => 4,
        }
    }

    unsafe fn add_object(&mut self, address: *const u8, object: usize) {
        let Some(definition) = self.schema.objects.get(object) else {
            return;
        };
        if definition.is_struct {
            let size = definition.byte_size.unwrap_or(0);
            self.add(address, usize::try_from(size).unwrap_or(0));
            return;
        }
        if !self.seen.insert((address, object)) {
            return;
        }
        self.add(address, 4);
        // SAFETY: a valid table.
        let table = unsafe { RawTable::new(address) };
        let (vtable, vtable_size) = table.vtable();
        self.add(vtable, vtable_size);
        for field in &definition.fields {
            // SAFETY: a field of a valid table.
            unsafe { self.add_field(table, definition, field) };
        }
    }

    unsafe fn add_field(
        &mut self,
        table: RawTable,
        object: &'a ResolvedObject,
        field: &'a ResolvedField,
    ) {
        let Some(at) = table.field(vtable_offset(field)) else {
            return;
        };
        let ty = &field.type_;
        let size = if field.is_offset_64 {
            8
        } else {
            self.inline_size(ty.base_type, ty)
        };
        self.add(at, size);
        if ty.base_type.is_scalar()
            || matches!(
                ty.base_type,
                BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_ARRAY
            )
        {
            return;
        }
        // SAFETY: all other fields are offsets, of either size.
        let target = unsafe {
            if field.is_offset_64 {
                at.add(u64::from_le_bytes(read(at)) as usize)
            } else {
                follow(at)
            }
        };
        let is_type_field =
            |other: &&ResolvedField| other.name.strip_suffix("_type") == Some(field.name.as_str());
        let type_field = || object.fields.iter().find(is_type_field);
        match ty.base_type {
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64 => {
                let types = type_field().and_then(|types| table.pointer(vtable_offset(types)));
                // SAFETY: a valid vector, and the one with its types.
                unsafe { self.add_vector(target, ty, types) };
            }
            BaseType::BASE_TYPE_UNION => {
                let types = type_field().and_then(|types| table.field(vtable_offset(types)));
                if let Some(types) = types {
                    // SAFETY: a valid value, and its type.
                    unsafe { self.add_union(target, ty, types) };
                }
            }
            // SAFETY: a valid value.
            base_type => unsafe { self.add_value(target, base_type, index(ty)) },
        }
    }

    /// Add what an offset points to, unless it is a vector or union.
    unsafe fn add_value(&mut self, target: *const u8, base_type: BaseType, object: usize) {
        // SAFETY: a valid value of this type.
        unsafe {
            match base_type {
                BaseType::BASE_TYPE_STRING => self.add(target, 4 + bytes(target).len()),
                _ => self.add_object(target, object),
            }
        }
    }

    unsafe fn add_union(&mut self, target: *const u8, ty: &ResolvedType, type_at: *const u8) {
        let Some(union_def) = self.schema.enums.get(index(ty)) else {
            return;
        };
        let size = union_def.underlying_type.base_type.scalar_byte_size();
        let mut value = [0; 8];
        // SAFETY: the type of a valid union.
        value[..size].copy_from_slice(unsafe { std::slice::from_raw_parts(type_at, size) });
        let value = i64::from_le_bytes(value);
        // The unsigned types are extended by zeros, negative values are rare.
        let bits = 8 * size as u32;
        let mask = u64::MAX >> (64 - bits);
        let variant = union_def
            .values
            .iter()
            .find(|variant| variant.value as u64 & mask == value as u64);
        if let Some(ty) = variant.and_then(|variant| variant.union_type.as_ref()) {
            // SAFETY: a valid value of this type.
            unsafe { self.add_value(target, ty.base_type, index(ty)) };
        }
    }

    unsafe fn add_vector(
        &mut self,
        vector: *const u8,
        ty: &ResolvedType,
        types: Option<*const u8>,
    ) {
        let element_type = ty.element_type_or_none();
        let size = self.inline_size(element_type, ty);
        // SAFETY: a valid vector, whose elements are what the type says.
        unsafe {
            let (length, header) = if ty.base_type == BaseType::BASE_TYPE_VECTOR64 {
                (u64::from_le_bytes(read(vector)) as usize, 8)
            } else {
                (read_u32(vector) as usize, 4)
            };
            self.add(vector, header + size * length);
            if element_type.is_scalar() || element_type == BaseType::BASE_TYPE_STRUCT {
                return;
            }
            for position in 0..length {
                let target = follow(vector.add(header + size * position));
                if element_type != BaseType::BASE_TYPE_UNION {
                    self.add_value(target, element_type, index(ty));
                    continue;
                }
                let Some(types) = types.filter(|types| position < read_u32(*types) as usize) else {
                    continue;
                };
                let type_size = self.schema.enums.get(index(ty)).map_or(1, |union_def| {
                    union_def.underlying_type.base_type.scalar_byte_size()
                });
                self.add_union(target, ty, types.add(4 + type_size * position));
            }
        }
    }
}

fn vtable_offset(field: &ResolvedField) -> u16 {
    let id = field.id.and_then(|id| u16::try_from(id).ok());
    id.and_then(|id| id.checked_mul(2)?.checked_add(4))
        .unwrap_or(u16::MAX - 2)
}
