//! Writes FlexBuffers. A port of `flexbuffers::Builder` of upstream's
//! `flexbuffers.h` (Apache-2.0), with the same layout: every vector uses the
//! narrowest elements that hold its values, and equal keys and strings are
//! stored once.

use std::collections::HashMap;

use super::{FlexBufferError, FlexType};

/// How many bytes a stored number has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum BitWidth {
    #[default]
    W8 = 0,
    W16 = 1,
    W32 = 2,
    W64 = 3,
}

impl BitWidth {
    fn bytes(self) -> usize {
        1 << self as usize
    }

    fn of_u64(value: u64) -> Self {
        match value {
            0..=0xFF => Self::W8,
            0x100..=0xFFFF => Self::W16,
            0x1_0000..=0xFFFF_FFFF => Self::W32,
            _ => Self::W64,
        }
    }

    fn of_i64(value: i64) -> Self {
        let doubled = (value as u64) << 1;
        Self::of_u64(if value >= 0 { doubled } else { !doubled })
    }

    fn of_f64(value: f64) -> Self {
        // Also not equal for a NaN.
        if f64::from(value as f32) == value {
            Self::W32
        } else {
            Self::W64
        }
    }
}

/// A value on the stack of the builder. [`Builder::last_value`] returns it, to
/// refer to the same data again.
#[derive(Debug, Clone, Copy)]
pub struct Value {
    ty: FlexType,
    /// The bits of the number, or the position of the data in the buffer.
    bits: u64,
    /// The width of the number, of the elements or of the size.
    width: BitWidth,
}

impl Value {
    fn packed_type(self, parent: BitWidth) -> u8 {
        let width = if self.ty.is_inline() {
            self.width.max(parent)
        } else {
            self.width
        };
        width as u8 | (self.ty as u8) << 2
    }

    /// The width that this value needs as element `index` of a vector that
    /// starts at `position`. An offset grows with the elements in front of it.
    fn element_width(self, position: usize, index: usize) -> BitWidth {
        if self.ty.is_inline() {
            return self.width;
        }
        [BitWidth::W8, BitWidth::W16, BitWidth::W32]
            .into_iter()
            .find(|width| {
                let bytes = width.bytes();
                let location = position.next_multiple_of(bytes) + index * bytes;
                BitWidth::of_u64((location as u64).wrapping_sub(self.bits)) == *width
            })
            .unwrap_or(BitWidth::W64)
    }
}

/// What a vector has besides its elements.
#[derive(Clone, Copy, Default)]
struct Layout {
    /// The size is a part of the type.
    is_fixed: bool,
    /// These are the keys or the values of a map.
    is_map: bool,
    /// The keys, for the values of a map.
    keys: Option<Value>,
}

/// Builds one FlexBuffer. Values are added to the innermost open vector or map;
/// in a map, a key goes before each value.
#[derive(Debug, Default)]
pub struct Builder {
    buffer: Vec<u8>,
    stack: Vec<Value>,
    keys: HashMap<Vec<u8>, u64>,
    strings: HashMap<Vec<u8>, u64>,
    minimum_width: BitWidth,
}

impl Builder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Use at least this width in vectors and maps from now on.
    pub fn force_minimum_width(&mut self, width: BitWidth) {
        self.minimum_width = width;
    }

    pub fn null(&mut self) {
        self.push(FlexType::Null, 0, BitWidth::W8);
    }

    pub fn bool(&mut self, value: bool) {
        self.push(FlexType::Bool, u64::from(value), BitWidth::W8);
    }

    pub fn int(&mut self, value: i64) {
        self.push(FlexType::Int, value as u64, BitWidth::of_i64(value));
    }

    pub fn uint(&mut self, value: u64) {
        self.push(FlexType::UInt, value, BitWidth::of_u64(value));
    }

    pub fn float(&mut self, value: f32) {
        self.push(FlexType::Float, f64::from(value).to_bits(), BitWidth::W32);
    }

    pub fn double(&mut self, value: f64) {
        self.push(FlexType::Float, value.to_bits(), BitWidth::of_f64(value));
    }

    /// The indirect numbers are stored outside of their vector, so that a wide
    /// one does not make all other elements wide.
    pub fn indirect_int(&mut self, value: i64) {
        let width = BitWidth::of_i64(value);
        self.push_indirect(FlexType::IndirectInt, value as u64, width);
    }

    pub fn indirect_uint(&mut self, value: u64) {
        let width = BitWidth::of_u64(value);
        self.push_indirect(FlexType::IndirectUInt, value, width);
    }

    pub fn indirect_float(&mut self, value: f32) {
        let bits = u64::from(value.to_bits());
        self.push_indirect(FlexType::IndirectFloat, bits, BitWidth::W32);
    }

    /// Unlike upstream, which writes the wrong half of a double that fits into 32
    /// bits.
    pub fn indirect_double(&mut self, value: f64) {
        match BitWidth::of_f64(value) {
            BitWidth::W64 => {
                self.push_indirect(FlexType::IndirectFloat, value.to_bits(), BitWidth::W64)
            }
            _ => self.indirect_float(value as f32),
        }
    }

    fn push_indirect(&mut self, ty: FlexType, bits: u64, width: BitWidth) {
        self.align(width);
        let position = self.position();
        self.write(bits, width);
        self.push(ty, position, width);
    }

    /// Add the key of the value that follows. A zero byte ends it.
    pub fn key(&mut self, key: &[u8]) {
        let position = self.position();
        let text = key.split(|&byte| byte == 0).next().unwrap_or_default();
        let shared = self.keys.get(text).copied().unwrap_or_else(|| {
            self.buffer.extend(key);
            self.buffer.push(0);
            self.keys.insert(text.to_vec(), position);
            position
        });
        self.push(FlexType::Key, shared, BitWidth::W8);
    }

    pub fn string(&mut self, text: &[u8]) {
        let width = BitWidth::of_u64(text.len() as u64);
        if let Some(&position) = self.strings.get(text) {
            self.push(FlexType::String, position, width);
            return;
        }
        let position = self.write_sized(text, width);
        self.buffer.push(0);
        self.strings.insert(text.to_vec(), position);
        self.push(FlexType::String, position, width);
    }

    pub fn blob(&mut self, data: &[u8]) {
        let width = BitWidth::of_u64(data.len() as u64);
        let position = self.write_sized(data, width);
        self.push(FlexType::Blob, position, width);
    }

    fn write_sized(&mut self, data: &[u8], width: BitWidth) -> u64 {
        self.align(width);
        self.write(data.len() as u64, width);
        let position = self.position();
        self.buffer.extend(data);
        position
    }

    /// Start a vector or a map. Pass the result to one of the `end_` functions.
    pub fn start(&self) -> usize {
        self.stack.len()
    }

    /// End a vector whose elements may have different types.
    pub fn end_vector(&mut self, start: usize) -> Result<(), FlexBufferError> {
        let elements = self.pop_from(start)?;
        let vector = self.write_vector(&elements, None);
        self.stack.push(Value {
            ty: FlexType::Vector,
            ..vector
        });
        Ok(())
    }

    /// End a vector whose elements are all of the same type: numbers, bools or
    /// keys. Strings work too, but are read as keys.
    pub fn end_typed_vector(&mut self, start: usize) -> Result<(), FlexBufferError> {
        let elements = self.pop_from(start)?;
        // Upstream gives this type to an empty vector.
        let element = elements.first().map_or(FlexType::Key, |first| first.ty);
        self.push_typed_vector(&elements, element, None)
    }

    /// Like [`Self::end_typed_vector`] with 2, 3 or 4 numbers; the length is a
    /// part of the type.
    pub fn end_fixed_vector(&mut self, start: usize) -> Result<(), FlexBufferError> {
        let elements = self.pop_from(start)?;
        let element = elements.first().map_or(FlexType::Null, |first| first.ty);
        self.push_typed_vector(&elements, element, Some(elements.len()))
    }

    fn push_typed_vector(
        &mut self,
        elements: &[Value],
        element: FlexType,
        length: Option<usize>,
    ) -> Result<(), FlexBufferError> {
        let ty = element
            .typed_vector(length)
            .filter(|_| elements.iter().all(|other| other.ty == element))
            .ok_or(FlexBufferError::Build(
                "there is no typed vector for these elements",
            ))?;
        let layout = Layout {
            is_fixed: length.is_some(),
            ..Layout::default()
        };
        let vector = self.write_elements(elements, layout);
        self.stack.push(Value { ty, ..vector });
        Ok(())
    }

    /// End a map. It is an error if a key occurs twice.
    pub fn end_map(&mut self, start: usize) -> Result<(), FlexBufferError> {
        let elements = self.pop_from(start)?;
        let mut pairs = Vec::new();
        for pair in elements.chunks(2) {
            match pair {
                [key, value] if key.ty == FlexType::Key => pairs.push((*key, *value)),
                _ => return Err(FlexBufferError::Build("a value in a map has no key")),
            }
        }
        // Readers use a binary search. Equal keys are the same position.
        let mut last = None;
        pairs.sort_by(|(a, _), (b, _)| self.key_at(a.bits).cmp(self.key_at(b.bits)));
        for (key, _) in &pairs {
            if last.replace(key.bits) == Some(key.bits) {
                return Err(FlexBufferError::Build("FlexBuffers map has duplicate keys"));
            }
        }
        let (keys, values): (Vec<_>, Vec<_>) = pairs.into_iter().unzip();
        let layout = Layout {
            is_map: true,
            ..Layout::default()
        };
        let keys = Value {
            ty: FlexType::VectorKey,
            ..self.write_elements(&keys, layout)
        };
        let map = self.write_vector(&values, Some(keys));
        self.stack.push(Value {
            ty: FlexType::Map,
            ..map
        });
        Ok(())
    }

    fn key_at(&self, position: u64) -> &[u8] {
        let rest = self.buffer.get(position as usize..).unwrap_or_default();
        rest.split(|&byte| byte == 0).next().unwrap_or_default()
    }

    /// The last value, to add the same data again with [`Self::reuse_value`].
    pub fn last_value(&self) -> Option<Value> {
        self.stack.last().copied()
    }

    /// Add a value of this builder again, without a copy of its data.
    pub fn reuse_value(&mut self, value: Value) {
        self.stack.push(value);
    }

    /// Write the root, which has to be the only value left, and return the
    /// buffer.
    pub fn finish(mut self) -> Result<Vec<u8>, FlexBufferError> {
        let [root] = self.stack[..] else {
            return Err(FlexBufferError::Build("there is not exactly one root"));
        };
        let width = root.element_width(self.buffer.len(), 0);
        self.align(width);
        self.write_value(root, width);
        self.buffer.push(root.packed_type(BitWidth::W8));
        self.buffer.push(width.bytes() as u8);
        Ok(self.buffer)
    }

    fn pop_from(&mut self, start: usize) -> Result<Vec<Value>, FlexBufferError> {
        if start > self.stack.len() {
            return Err(FlexBufferError::Build("vectors are not ended in order"));
        }
        Ok(self.stack.split_off(start))
    }

    /// An untyped vector: the elements, and then their types.
    fn write_vector(&mut self, elements: &[Value], keys: Option<Value>) -> Value {
        let layout = Layout {
            is_map: keys.is_some(),
            keys,
            ..Layout::default()
        };
        let vector = self.write_elements(elements, layout);
        let types = elements.iter().map(|value| value.packed_type(vector.width));
        self.buffer.extend(types);
        vector
    }

    /// Write a vector and return where it is. Its type is left to the caller.
    fn write_elements(&mut self, elements: &[Value], layout: Layout) -> Value {
        let size = elements.len() as u64;
        let start = self.buffer.len();
        let mut width = self.minimum_width.max(BitWidth::of_u64(size));
        let mut prefix = 1;
        if let Some(keys) = layout.keys {
            width = width.max(keys.element_width(start, 0));
            prefix += 2;
        }
        // Upstream takes the elements of a map from a list of both keys and
        // values, and their distance there for that in the buffer.
        let step = if layout.is_map { 2 } else { 1 };
        for (index, value) in elements.iter().enumerate() {
            width = width.max(value.element_width(start, index * step + prefix));
        }
        self.align(width);
        if let Some(keys) = layout.keys {
            self.write(self.position() - keys.bits, width);
            self.write(keys.width.bytes() as u64, width);
        }
        if !layout.is_fixed {
            self.write(size, width);
        }
        let position = self.position();
        for &value in elements {
            self.write_value(value, width);
        }
        Value {
            ty: FlexType::Null,
            bits: position,
            width,
        }
    }

    fn write_value(&mut self, value: Value, width: BitWidth) {
        let bits = match value.ty {
            FlexType::Float if width == BitWidth::W32 => {
                u64::from((f64::from_bits(value.bits) as f32).to_bits())
            }
            ty if ty.is_inline() => value.bits,
            _ => self.position() - value.bits,
        };
        self.write(bits, width);
    }

    fn write(&mut self, bits: u64, width: BitWidth) {
        self.buffer.extend(&bits.to_le_bytes()[..width.bytes()]);
    }

    fn align(&mut self, width: BitWidth) {
        let aligned = self.buffer.len().next_multiple_of(width.bytes());
        self.buffer.resize(aligned, 0);
    }

    fn position(&self) -> u64 {
        self.buffer.len() as u64
    }

    fn push(&mut self, ty: FlexType, bits: u64, width: BitWidth) {
        self.stack.push(Value { ty, bits, width });
    }
}
