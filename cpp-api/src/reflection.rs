//! The functions of `reflection.cpp` of upstream (Apache-2.0): access to a
//! buffer with a binary schema.
//!
//! The schema is only known by its address, as in C++. Where the size of the
//! buffer is known, all access to it is checked.

use std::ffi::c_void;

use flatc_rs_compiler::json::escape_string;
use flatc_rs_compiler::reflection::reflection as refl;

use crate::raw_table::{bytes, follow, read, RawTable};

/// Offsets and lengths have this size.
const OFFSET: usize = 4;
/// `sizeof(largest_scalar_t)`.
const LARGEST_SCALAR: usize = 8;

#[derive(Clone, Copy)]
pub struct Schema(pub RawTable);

#[derive(Clone, Copy)]
pub struct Object(pub RawTable);

#[derive(Clone, Copy)]
pub struct Field(pub RawTable);

/// What a value is.
#[derive(Clone, Copy)]
struct Kind {
    base_type: refl::BaseType,
    element: refl::BaseType,
    index: i32,
}

impl Kind {
    fn new(ty: RawTable) -> Self {
        Self {
            base_type: refl::BaseType(ty.u8(refl::Type::VT_BASE_TYPE) as i8),
            element: refl::BaseType(ty.u8(refl::Type::VT_ELEMENT) as i8),
            index: ty.i32(refl::Type::VT_INDEX, -1),
        }
    }

    fn elements(self) -> Self {
        Self {
            base_type: self.element,
            element: refl::BaseType::None,
            ..self
        }
    }
}

impl Schema {
    fn object(self, index: i32) -> Option<Object> {
        let mut objects = self.0.tables(refl::Schema::VT_OBJECTS);
        objects.nth(usize::try_from(index).ok()?).map(Object)
    }

    fn root(self) -> Option<Object> {
        self.0.table(refl::Schema::VT_ROOT_TABLE).map(Object)
    }

    /// The types of the variants of the union with this index, by value.
    fn variants(self, union_index: i32) -> impl Iterator<Item = (i64, Kind)> {
        let index = usize::try_from(union_index).unwrap_or(usize::MAX);
        let union_def = self.0.tables(refl::Schema::VT_ENUMS).nth(index);
        let values = union_def.map(|union_def| union_def.tables(refl::Enum::VT_VALUES));
        values.into_iter().flatten().filter_map(|value| {
            let ty = value.table(refl::EnumVal::VT_UNION_TYPE)?;
            Some((value.i64(refl::EnumVal::VT_VALUE), Kind::new(ty)))
        })
    }

    fn variant(self, union_index: i32, value: u8) -> Option<Kind> {
        let mut variants = self.variants(union_index);
        let variant = variants.find(|(other, _)| value != 0 && *other == i64::from(value));
        variant.map(|(_, kind)| kind)
    }

    fn size(self, kind: Kind) -> usize {
        match kind.base_type {
            refl::BaseType::Obj => match self.object(kind.index) {
                Some(object) if object.is_struct() => object.byte_size(),
                _ => OFFSET,
            },
            base_type => size(base_type),
        }
    }
}

impl Object {
    fn name(self) -> &'static [u8] {
        self.0.string(refl::Object::VT_NAME)
    }

    fn fields(self) -> impl ExactSizeIterator<Item = Field> {
        self.0.tables(refl::Object::VT_FIELDS).map(Field)
    }

    fn is_struct(self) -> bool {
        self.0.bool(refl::Object::VT_IS_STRUCT)
    }

    fn byte_size(self) -> usize {
        usize::try_from(self.0.i32(refl::Object::VT_BYTESIZE, 0)).unwrap_or(0)
    }

    fn alignment(self) -> usize {
        usize::try_from(self.0.i32(refl::Object::VT_MINALIGN, 0)).unwrap_or(0)
    }
}

impl Field {
    fn name(self) -> &'static [u8] {
        self.0.string(refl::Field::VT_NAME)
    }

    fn kind(self) -> Kind {
        let none = Kind {
            base_type: refl::BaseType::None,
            element: refl::BaseType::None,
            index: -1,
        };
        self.0.table(refl::Field::VT_TYPE_).map_or(none, Kind::new)
    }

    fn offset(self) -> u16 {
        self.0.u16(refl::Field::VT_OFFSET)
    }

    /// The offset of the field with the types, for one with a union.
    fn type_offset(self) -> u16 {
        self.offset().saturating_sub(2)
    }

    fn is_required(self) -> bool {
        self.0.bool(refl::Field::VT_REQUIRED)
    }
}

/// `GetTypeSize`.
fn size(base_type: refl::BaseType) -> usize {
    match base_type {
        refl::BaseType::UType
        | refl::BaseType::Bool
        | refl::BaseType::Byte
        | refl::BaseType::UByte => 1,
        refl::BaseType::Short | refl::BaseType::UShort => 2,
        refl::BaseType::Long | refl::BaseType::ULong | refl::BaseType::Double => 8,
        _ => 4,
    }
}

fn is_scalar(base_type: refl::BaseType) -> bool {
    (refl::BaseType::UType..=refl::BaseType::Double).contains(&base_type)
}

/// `ForAllFields`: the addresses of the fields, by id.
pub fn fields_by_id(object: Object, reverse: bool, mut visit: impl FnMut(*const u8)) {
    let mut fields: Vec<Field> = object.fields().collect();
    fields.sort_by_key(|field| field.0.u16(refl::Field::VT_ID));
    if reverse {
        fields.reverse();
    }
    for field in fields {
        visit(field.0.address());
    }
}

// ---------------------------------------------------------------------------
// Values of any type
// ---------------------------------------------------------------------------

/// `GetAnyValueI`.
///
/// # Safety
///
/// There must be a valid value of this type at `data`.
pub unsafe fn get_integer(base_type: refl::BaseType, data: *const u8) -> i64 {
    // SAFETY: as promised by the caller.
    unsafe {
        match base_type {
            refl::BaseType::UType | refl::BaseType::Bool | refl::BaseType::UByte => (*data).into(),
            refl::BaseType::Byte => i8::from_le_bytes(read(data)).into(),
            refl::BaseType::Short => i16::from_le_bytes(read(data)).into(),
            refl::BaseType::UShort => u16::from_le_bytes(read(data)).into(),
            refl::BaseType::Int => i32::from_le_bytes(read(data)).into(),
            refl::BaseType::UInt => u32::from_le_bytes(read(data)).into(),
            refl::BaseType::Long | refl::BaseType::ULong => i64::from_le_bytes(read(data)),
            refl::BaseType::Float => f32::from_le_bytes(read(data)) as i64,
            refl::BaseType::Double => f64::from_le_bytes(read(data)) as i64,
            refl::BaseType::String => integer(bytes(follow(data))),
            _ => 0,
        }
    }
}

/// `GetAnyValueF`.
///
/// # Safety
///
/// There must be a valid value of this type at `data`.
pub unsafe fn get_float(base_type: refl::BaseType, data: *const u8) -> f64 {
    // SAFETY: as promised by the caller.
    unsafe {
        match base_type {
            refl::BaseType::Float => f32::from_le_bytes(read(data)).into(),
            refl::BaseType::Double => f64::from_le_bytes(read(data)),
            refl::BaseType::String => float(bytes(follow(data))),
            _ => get_integer(base_type, data) as f64,
        }
    }
}

/// `GetAnyValueS`: text to look at, which is not JSON.
///
/// # Safety
///
/// There must be a valid value of this type at `data`. For a table or struct
/// it is the type with the index `index` in `schema`.
pub unsafe fn get_text(
    base_type: refl::BaseType,
    data: *const u8,
    schema: Option<Schema>,
    index: i32,
) -> Vec<u8> {
    // SAFETY: as promised by the caller.
    unsafe {
        match base_type {
            refl::BaseType::Float | refl::BaseType::Double => {
                float_text(get_float(base_type, data)).into_bytes()
            }
            refl::BaseType::String => bytes(follow(data)).to_vec(),
            refl::BaseType::Obj => {
                let Some((schema, object)) =
                    schema.and_then(|schema| Some((schema, schema.object(index)?)))
                else {
                    return b"(table)".to_vec();
                };
                let mut text = object.name().to_vec();
                if object.is_struct() {
                    text.extend(b"(struct)");
                    return text;
                }
                text.extend(b" { ");
                let table = RawTable::new(follow(data));
                for field in object.fields() {
                    let Some(at) = table.field(field.offset()) else {
                        continue;
                    };
                    let kind = field.kind();
                    let mut value = get_text(kind.base_type, at, Some(schema), kind.index);
                    if kind.base_type == refl::BaseType::String {
                        value = escape_string(&value, true, false)
                            .unwrap_or_default()
                            .into_bytes();
                    }
                    text.extend(field.name());
                    text.extend(b": ");
                    text.extend(value);
                    text.extend(b", ");
                }
                text.push(b'}');
                text
            }
            refl::BaseType::Vector => b"[(elements)]".to_vec(),
            refl::BaseType::Union => b"(union)".to_vec(),
            refl::BaseType::ULong => u64::from_le_bytes(read(data)).to_string().into_bytes(),
            _ => get_integer(base_type, data).to_string().into_bytes(),
        }
    }
}

/// `SetAnyValueI`. Strings and other types are left as they are.
///
/// # Safety
///
/// `data` must be valid for writing a value of this type.
pub unsafe fn set_integer(base_type: refl::BaseType, data: *mut u8, value: i64) {
    match base_type {
        // SAFETY: as promised by the caller.
        refl::BaseType::Float | refl::BaseType::Double => unsafe {
            set_float(base_type, data, value as f64);
        },
        _ if is_scalar(base_type) => {
            let stored = value.to_le_bytes();
            // SAFETY: as promised by the caller; a scalar has up to 8 bytes.
            unsafe { data.copy_from_nonoverlapping(stored.as_ptr(), size(base_type)) };
        }
        _ => {}
    }
}

/// `SetAnyValueF`.
///
/// # Safety
///
/// `data` must be valid for writing a value of this type.
pub unsafe fn set_float(base_type: refl::BaseType, data: *mut u8, value: f64) {
    // SAFETY: as promised by the caller.
    unsafe {
        match base_type {
            refl::BaseType::Float => {
                data.cast::<[u8; 4]>().write((value as f32).to_le_bytes());
            }
            refl::BaseType::Double => data.cast::<[u8; 8]>().write(value.to_le_bytes()),
            _ => set_integer(base_type, data, value as i64),
        }
    }
}

/// `SetAnyValueS`.
///
/// # Safety
///
/// `data` must be valid for writing a value of this type.
pub unsafe fn set_text(base_type: refl::BaseType, data: *mut u8, text: &[u8]) {
    // SAFETY: as promised by the caller.
    unsafe {
        match base_type {
            refl::BaseType::Float | refl::BaseType::Double => {
                set_float(base_type, data, float(text));
            }
            _ => set_integer(base_type, data, integer(text)),
        }
    }
}

/// `StringToInt`: 0 unless the whole text is an integer that fits.
fn integer(text: &[u8]) -> i64 {
    let text = std::str::from_utf8(text).ok();
    text.and_then(|text| text.trim_start().parse().ok())
        .unwrap_or(0)
}

/// 0 unless the whole text is a number.
fn float(text: &[u8]) -> f64 {
    let text = std::str::from_utf8(text).ok();
    text.and_then(|text| text.trim_start().parse().ok())
        .unwrap_or(0.0)
}

/// `NumToString`: up to 12 decimals.
fn float_text(value: f64) -> String {
    let text = format!("{value:.12}").to_lowercase();
    if !value.is_finite() {
        return text;
    }
    let text = text.trim_end_matches('0');
    match text.strip_suffix('.') {
        Some(whole) => format!("{whole}.0"),
        None => text.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Resizing
// ---------------------------------------------------------------------------

/// A buffer in which `delta` bytes are about to be inserted at `start`.
struct Resize<'a> {
    schema: Schema,
    buffer: &'a mut Vec<u8>,
    start: usize,
    delta: i32,
    /// One entry per 4 bytes: whether the offset there is changed already, and
    /// so does not point to anything yet.
    is_changed: Vec<bool>,
}

/// Insert bytes at `start`, or remove them in front of it if `delta` is
/// negative, and correct all offsets across it. `delta` is rounded up to keep
/// the alignment.
fn resize(
    schema: Schema,
    root_table: Option<Object>,
    buffer: &mut Vec<u8>,
    start: usize,
    delta: i32,
) {
    let mask = LARGEST_SCALAR as i32 - 1;
    let delta = (delta + mask) & !mask;
    if delta == 0 {
        return;
    }
    let is_changed = vec![false; buffer.len() / OFFSET + 1];
    let mut resize = Resize {
        schema,
        buffer,
        start,
        delta,
        is_changed,
    };
    let root = resize.read_u32(0) as usize;
    resize.straddle(0, root, 0, 1);
    if let Some(root_table) = root_table.or(schema.root()) {
        resize.table(root_table, root);
    }
    let count = delta.unsigned_abs() as usize;
    if delta > 0 {
        buffer.splice(start..start, std::iter::repeat_n(0, count));
    } else {
        buffer.drain(start - count..start);
    }
}

impl Resize<'_> {
    fn read_u16(&self, at: usize) -> u16 {
        u16::from_le_bytes([self.buffer[at], self.buffer[at + 1]])
    }

    fn read_u32(&self, at: usize) -> u32 {
        let mut value = [0; 4];
        value.copy_from_slice(&self.buffer[at..at + 4]);
        u32::from_le_bytes(value)
    }

    /// Correct the offset at `at` if `start` is between `first` and `second`.
    fn straddle(&mut self, first: usize, second: usize, at: usize, direction: i32) {
        if first <= self.start && second >= self.start {
            let value = self.read_u32(at) as i32 + self.delta * direction;
            self.buffer[at..at + 4].copy_from_slice(&value.to_le_bytes());
            self.is_changed[at / OFFSET] = true;
        }
    }

    /// Correct the offset at `at`, and return where it points to. `None` if it
    /// is changed already.
    fn offset(&mut self, at: usize) -> Option<usize> {
        if self.is_changed[at / OFFSET] {
            return None;
        }
        let target = at + self.read_u32(at) as usize;
        self.straddle(at, target, at, 1);
        Some(target)
    }

    fn field(&self, table: usize, vtable: usize, offset: u16) -> Option<usize> {
        if offset >= self.read_u16(vtable) {
            return None;
        }
        let field = self.read_u16(vtable + usize::from(offset));
        (field != 0).then_some(table + usize::from(field))
    }

    fn table(&mut self, object: Object, table: usize) {
        if self.is_changed[table / OFFSET] {
            return;
        }
        let vtable = (table as i64 - i64::from(self.read_u32(table) as i32)) as usize;
        // All fields point forwards, so nothing after `start` crosses it.
        if self.start <= table {
            self.straddle(vtable, table, table, -1);
            return;
        }
        for field in object.fields() {
            let kind = field.kind();
            let is_inline = is_scalar(kind.base_type) || self.is_struct(kind);
            let at = self.field(table, vtable, field.offset());
            let Some(at) = at.filter(|_| !is_inline) else {
                continue;
            };
            let Some(target) = self.offset(at) else {
                continue;
            };
            let types = self.field(table, vtable, field.type_offset());
            match kind.base_type {
                refl::BaseType::Vector => self.vector(kind, target, types),
                refl::BaseType::Union => {
                    let value = types.map_or(0, |types| self.buffer[types]);
                    if let Some(variant) = self.schema.variant(kind.index, value) {
                        self.value(variant, target);
                    }
                }
                _ => self.value(kind, target),
            }
        }
        // Last, since the fields are found by it.
        self.straddle(table, vtable, table, -1);
    }

    fn is_struct(&self, kind: Kind) -> bool {
        kind.base_type == refl::BaseType::Obj
            && self
                .schema
                .object(kind.index)
                .is_some_and(Object::is_struct)
    }

    /// Visit what an offset points to, unless it is a vector or union.
    fn value(&mut self, kind: Kind, target: usize) {
        if kind.base_type != refl::BaseType::Obj {
            return;
        }
        if let Some(object) = self.schema.object(kind.index) {
            if !object.is_struct() {
                self.table(object, target);
            }
        }
    }

    fn vector(&mut self, kind: Kind, vector: usize, types: Option<usize>) {
        let elements = kind.elements();
        if is_scalar(elements.base_type) || self.is_struct(elements) {
            return;
        }
        // The vector of types may be on the other side of `start`.
        let types = types.map(|types| {
            let mut target = types + self.read_u32(types) as usize;
            if self.is_changed[types / OFFSET] {
                target = target.wrapping_add_signed(-(self.delta as isize));
            }
            target + OFFSET
        });
        for index in 0..self.read_u32(vector) as usize {
            let Some(target) = self.offset(vector + OFFSET * (1 + index)) else {
                continue;
            };
            if elements.base_type != refl::BaseType::Union {
                self.value(elements, target);
                continue;
            }
            let value = types.map_or(0, |types| self.buffer[types + index]);
            if let Some(variant) = self.schema.variant(kind.index, value) {
                self.value(variant, target);
            }
        }
    }
}

/// `SetString`: replace the string at `string` in the buffer.
pub fn set_string(
    schema: Schema,
    root_table: Option<Object>,
    buffer: &mut Vec<u8>,
    string: usize,
    text: &[u8],
) {
    let start = string + OFFSET;
    let mut length = [0; 4];
    length.copy_from_slice(&buffer[string..start]);
    let old_length = u32::from_le_bytes(length) as usize;
    if old_length != text.len() {
        // Leave no parts of the old one.
        buffer[start..start + old_length].fill(0);
        let delta = text.len() as i32 - old_length as i32;
        resize(schema, root_table, buffer, start, delta);
        buffer[string..start].copy_from_slice(&(text.len() as u32).to_le_bytes());
    }
    buffer[start..start + text.len()].copy_from_slice(text);
    buffer[start + text.len()] = 0;
}

/// The vector to resize: where it is, and what it has.
#[repr(C)]
pub struct VectorSize {
    pub position: usize,
    pub length: u32,
    pub element_size: u32,
}

/// `ResizeAnyVector`: new elements are 0. Returns where they start.
pub fn resize_vector(
    schema: Schema,
    root_table: Option<Object>,
    buffer: &mut Vec<u8>,
    vector: &VectorSize,
    new_length: u32,
) -> usize {
    let element_size = vector.element_size as usize;
    let data = vector.position + OFFSET;
    let end = data + element_size * vector.length as usize;
    if new_length != vector.length {
        if new_length < vector.length {
            // Some of these stay in the buffer because of the alignment.
            buffer[data + element_size * new_length as usize..end].fill(0);
        }
        let delta = (i64::from(new_length) - i64::from(vector.length)) * element_size as i64;
        resize(schema, root_table, buffer, end, delta as i32);
        buffer[vector.position..data].copy_from_slice(&new_length.to_le_bytes());
    }
    end
}

/// `AddFlatBuffer`: append another buffer, and return where its root is.
pub fn add_buffer(buffer: &mut Vec<u8>, other: &[u8]) -> Option<usize> {
    let root = other.first_chunk().map(|root| u32::from_le_bytes(*root))? as usize;
    if root < OFFSET || root >= other.len() {
        return None;
    }
    // Without its root offset, the rest has to start 4 bytes later.
    while buffer.len() % LARGEST_SCALAR != OFFSET {
        buffer.push(0);
    }
    let position = buffer.len() + root - OFFSET;
    buffer.extend(&other[OFFSET..]);
    Some(position)
}

// ---------------------------------------------------------------------------
// Copying
// ---------------------------------------------------------------------------

/// The methods of a `FlatBufferBuilder`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Builder {
    context: *mut c_void,
    string: unsafe extern "C" fn(*mut c_void, crate::ffi::Bytes) -> u32,
    offsets: unsafe extern "C" fn(*mut c_void, *const u32, usize) -> u32,
    /// The elements, their number, size and alignment.
    vector: unsafe extern "C" fn(*mut c_void, *const u8, usize, usize, usize) -> u32,
    /// The bytes, their number and the alignment.
    structure: unsafe extern "C" fn(*mut c_void, *const u8, usize, usize) -> u32,
    start_table: unsafe extern "C" fn(*mut c_void) -> u32,
    /// The field, its bytes, their number and the alignment.
    inline: unsafe extern "C" fn(*mut c_void, u16, *const u8, usize, usize),
    offset: unsafe extern "C" fn(*mut c_void, u16, u32),
    end_table: unsafe extern "C" fn(*mut c_void, u32) -> u32,
}

/// The methods are only called with valid objects, and with a builder that the
/// glue made for this call.
impl Builder {
    /// `CopyTable`.
    ///
    /// # Safety
    ///
    /// There must be a valid object of the type `object` of `schema` at `at`,
    /// and `self` must have the functions of the glue with a valid builder.
    pub unsafe fn copy_object(self, schema: Schema, object: Object, at: *const u8) -> u32 {
        // SAFETY: as promised by the caller.
        unsafe {
            if object.is_struct() {
                return (self.structure)(self.context, at, object.byte_size(), object.alignment());
            }
            let table = RawTable::new(at);
            let present: Vec<_> = object
                .fields()
                .filter_map(|field| Some((field, table.field(field.offset())?)))
                .collect();
            // What the fields point to has to be written before the table.
            let mut offsets = Vec::with_capacity(present.len());
            for (field, at) in &present {
                offsets.push(self.copy_target(schema, table, *field, *at));
            }
            let start = (self.start_table)(self.context);
            for ((field, at), offset) in present.into_iter().zip(offsets) {
                if let Some(offset) = offset {
                    (self.offset)(self.context, field.offset(), offset);
                    continue;
                }
                let kind = field.kind();
                let size = schema.size(kind);
                let alignment = match schema.object(kind.index) {
                    Some(object) if kind.base_type == refl::BaseType::Obj => object.alignment(),
                    _ => size,
                };
                (self.inline)(self.context, field.offset(), at, size, alignment);
            }
            (self.end_table)(self.context, start)
        }
    }

    /// Copy what the field points to, or return `None` if it has no offset.
    unsafe fn copy_target(
        self,
        schema: Schema,
        table: RawTable,
        field: Field,
        at: *const u8,
    ) -> Option<u32> {
        let kind = field.kind();
        // SAFETY: as promised by the caller.
        unsafe {
            match kind.base_type {
                refl::BaseType::Union => {
                    let variant = schema.variant(kind.index, table.u8(field.type_offset()))?;
                    self.copy_value(schema, variant, follow(at))
                }
                refl::BaseType::Vector => {
                    let types = table.pointer(field.type_offset());
                    Some(self.copy_vector(schema, kind, follow(at), types))
                }
                refl::BaseType::Obj if schema.object(kind.index)?.is_struct() => None,
                base_type if is_scalar(base_type) => None,
                _ => self.copy_value(schema, kind, follow(at)),
            }
        }
    }

    unsafe fn copy_value(self, schema: Schema, kind: Kind, at: *const u8) -> Option<u32> {
        // SAFETY: as promised by the caller.
        unsafe {
            if kind.base_type == refl::BaseType::String {
                return Some((self.string)(self.context, bytes(at).into()));
            }
            Some(self.copy_object(schema, schema.object(kind.index)?, at))
        }
    }

    unsafe fn copy_vector(
        self,
        schema: Schema,
        kind: Kind,
        vector: *const u8,
        types: Option<*const u8>,
    ) -> u32 {
        let elements = kind.elements();
        // SAFETY: as promised by the caller.
        unsafe {
            let length = u32::from_le_bytes(read(vector)) as usize;
            let data = vector.add(OFFSET);
            let object = schema
                .object(kind.index)
                .filter(|_| elements.base_type == refl::BaseType::Obj);
            let structure = object.filter(|object| object.is_struct());
            if structure.is_some() || is_scalar(elements.base_type) {
                let size = schema.size(elements);
                let alignment = structure.map_or(size, Object::alignment);
                return (self.vector)(self.context, data, length, size, alignment);
            }
            let mut offsets = Vec::with_capacity(length);
            for index in 0..length {
                let element = if elements.base_type == refl::BaseType::Union {
                    let value = types.map_or(0, |types| *types.add(OFFSET + index));
                    schema.variant(kind.index, value)
                } else {
                    Some(elements)
                };
                let target = follow(data.add(OFFSET * index));
                let offset = element.and_then(|kind| self.copy_value(schema, kind, target));
                offsets.push(offset.unwrap_or(0));
            }
            (self.offsets)(self.context, offsets.as_ptr(), length)
        }
    }
}

// ---------------------------------------------------------------------------
// Verifying
// ---------------------------------------------------------------------------

/// Upstream's `Verifier` and `VerifyObject`.
pub struct Verifier<'a> {
    pub schema: Schema,
    pub buffer: &'a [u8],
    pub max_depth: u32,
    pub max_tables: u32,
    depth: u32,
    tables: u32,
}

/// Where the vtable and the table start.
#[derive(Clone, Copy)]
struct TableAt {
    table: usize,
    vtable: usize,
    vtable_size: usize,
}

impl<'a> Verifier<'a> {
    pub fn new(schema: Schema, buffer: &'a [u8], max_depth: u32, max_tables: u32) -> Self {
        Self {
            schema,
            buffer,
            max_depth,
            max_tables,
            depth: 0,
            tables: 0,
        }
    }

    /// Whether the buffer has a valid table with the type `root`. Its offset is
    /// at `start`.
    pub fn verify(&mut self, root: Object, start: usize) -> bool {
        self.object(root, self.follow(start)).is_some()
    }

    /// `size` bytes at `at`, if they are in the buffer and `at` is aligned.
    fn range(&self, at: usize, size: usize, alignment: usize) -> Option<&'a [u8]> {
        if !at.is_multiple_of(alignment.max(1)) {
            return None;
        }
        self.buffer.get(at..at.checked_add(size)?)
    }

    fn u16(&self, at: usize) -> Option<u16> {
        let bytes = self.range(at, 2, 2)?;
        bytes.first_chunk().map(|bytes| u16::from_le_bytes(*bytes))
    }

    fn u32(&self, at: usize) -> Option<u32> {
        let bytes = self.range(at, 4, 4)?;
        bytes.first_chunk().map(|bytes| u32::from_le_bytes(*bytes))
    }

    /// Where the offset at `at` points to. An offset of 0 is not valid.
    fn follow(&self, at: usize) -> Option<usize> {
        let offset = self.u32(at).filter(|offset| *offset != 0)?;
        at.checked_add(offset as usize)
    }

    /// The position of a field; outside the buffer if the table is damaged.
    fn field(&self, at: TableAt, offset: u16) -> Option<usize> {
        let offset = usize::from(offset);
        if offset + 2 > at.vtable_size {
            return None;
        }
        let field = self.u16(at.vtable + offset).unwrap_or(0);
        (field != 0).then(|| at.table + usize::from(field))
    }

    // From here on, `None` means that something is not valid.

    fn object(&mut self, object: Object, table: Option<usize>) -> Option<()> {
        let table = table?;
        let distance = self.u32(table)? as i32;
        let vtable = usize::try_from(table as i64 - i64::from(distance)).ok()?;
        self.depth += 1;
        self.tables += 1;
        if self.depth > self.max_depth || self.tables > self.max_tables {
            return None;
        }
        let vtable_size = usize::from(self.u16(vtable)?);
        self.range(vtable, vtable_size, 2)?;
        if vtable_size % 2 != 0 {
            return None;
        }
        let at = TableAt {
            table,
            vtable,
            vtable_size,
        };
        for field in object.fields() {
            self.verify_field(at, field)?;
        }
        self.depth -= 1;
        Some(())
    }

    fn verify_field(&mut self, table: TableAt, field: Field) -> Option<()> {
        let kind = field.kind();
        let Some(at) = self.field(table, field.offset()) else {
            return (!field.is_required()).then_some(());
        };
        match kind.base_type {
            refl::BaseType::Vector => {
                let vector = self.follow(at)?;
                let types = self.field(table, field.type_offset());
                self.vector(kind, vector, types)
            }
            refl::BaseType::Union => {
                let types = self.field(table, field.type_offset());
                let value = match types {
                    Some(types) => *self.buffer.get(types)?,
                    None => 0,
                };
                self.union_value(kind.index, value, self.follow(at))
            }
            refl::BaseType::String => self.string(self.follow(at)?),
            refl::BaseType::Obj => {
                let object = self.schema.object(kind.index)?;
                if object.is_struct() {
                    self.range(at, object.byte_size(), object.alignment())?;
                    return Some(());
                }
                self.object(object, Some(self.follow(at)?))
            }
            base_type if is_scalar(base_type) => {
                self.range(at, size(base_type), size(base_type))?;
                Some(())
            }
            _ => None,
        }
    }

    fn union_value(&mut self, index: i32, value: u8, target: Option<usize>) -> Option<()> {
        if value == 0 {
            return Some(());
        }
        let variant = self.schema.variant(index, value)?;
        match variant.base_type {
            refl::BaseType::String => self.string(target?),
            refl::BaseType::Obj => {
                let object = self.schema.object(variant.index)?;
                if object.is_struct() {
                    self.range(target?, object.byte_size(), object.alignment())?;
                    return Some(());
                }
                self.object(object, target)
            }
            _ => None,
        }
    }

    fn string(&self, at: usize) -> Option<()> {
        let end = self.elements(at, 1)?;
        (self.buffer.get(end) == Some(&0)).then_some(())
    }

    /// Check the size of a vector, and return where it ends.
    fn elements(&self, at: usize, size: usize) -> Option<usize> {
        let length = self.u32(at)? as usize;
        let size = length.checked_mul(size)?;
        let data = at + OFFSET;
        self.range(data, size, 1)?;
        Some(data + size)
    }

    fn vector(&mut self, kind: Kind, vector: usize, types: Option<usize>) -> Option<()> {
        let elements = kind.elements();
        self.elements(vector, self.schema.size(elements))?;
        let object = match elements.base_type {
            refl::BaseType::Obj => Some(self.schema.object(kind.index)?),
            _ => None,
        };
        if object.is_some_and(Object::is_struct) || is_scalar(elements.base_type) {
            return Some(());
        }
        let length = self.u32(vector)? as usize;
        let types = match elements.base_type {
            refl::BaseType::Union => {
                let types = self.follow(types?)?;
                self.elements(types, 1)?;
                if self.u32(types)? as usize != length {
                    return None;
                }
                types + OFFSET
            }
            refl::BaseType::String | refl::BaseType::Obj => 0,
            _ => return None,
        };
        for index in 0..length {
            let target = self.follow(vector + OFFSET * (1 + index));
            match object {
                Some(object) => self.object(object, target)?,
                None if elements.base_type == refl::BaseType::String => self.string(target?)?,
                None => self.union_value(kind.index, *self.buffer.get(types + index)?, target)?,
            }
        }
        Some(())
    }
}
