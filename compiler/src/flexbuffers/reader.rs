//! Reads FlexBuffers. A port of `flexbuffers::Reference` and its `ToString` of
//! upstream's `flexbuffers.h` (Apache-2.0). All positions in a buffer are
//! checked when they are used, with the conditions of upstream's `Verifier`.

use super::{FlexBufferError, FlexType, MAX_DEPTH};
use crate::idl_lexer::escape_string;

/// Vectors may share their elements, so a small buffer can hold a huge value.
const MAX_WRITTEN_VALUES: usize = 1 << 26;

type Read<T> = Result<T, FlexBufferError>;

/// How [`Reference::to_text`] writes a value.
#[derive(Debug, Clone, Default)]
pub struct TextOptions {
    /// Write all keys in quotes, as JSON needs them. Otherwise, only those that
    /// are not identifiers.
    pub quote_keys: bool,
    /// Write other characters than ASCII as they are.
    pub natural_utf8: bool,
    /// Write every element on a line of its own, indented by this.
    pub indent: Option<String>,
}

/// A value in a buffer.
#[derive(Debug, Clone, Copy)]
pub struct Reference<'a> {
    buffer: &'a [u8],
    /// Where the number or the offset to the data is, and its width in bytes.
    position: usize,
    parent_width: usize,
    /// The width of what the offset leads to.
    width: usize,
    ty: FlexType,
}

impl<'a> Reference<'a> {
    /// The value that the whole buffer holds.
    pub fn root(buffer: &'a [u8]) -> Read<Self> {
        let [data @ .., packed_type, width] = buffer else {
            return Err(FlexBufferError::Corrupt("it is too short"));
        };
        let width = usize::from(*width);
        if !matches!(width, 1 | 2 | 4 | 8) {
            return Err(FlexBufferError::Corrupt("it has an invalid width"));
        }
        let position = data
            .len()
            .checked_sub(width)
            .ok_or(FlexBufferError::Corrupt("it is too short"))?;
        Self::new(buffer, position, width, *packed_type)
    }

    fn new(buffer: &'a [u8], position: usize, parent_width: usize, packed: u8) -> Read<Self> {
        let ty = FlexType::from_number(packed >> 2)
            .ok_or(FlexBufferError::Corrupt("it has an unknown type"))?;
        Ok(Self {
            buffer,
            position,
            parent_width,
            width: 1 << (packed & 3),
            ty,
        })
    }

    pub fn flex_type(&self) -> FlexType {
        self.ty
    }

    pub fn is_null(&self) -> bool {
        self.ty == FlexType::Null
    }

    /// The value of a signed or unsigned number that fits. A float is
    /// truncated, a bool is 0 or 1, and other values are `None`.
    pub fn as_i64(&self) -> Read<Option<i64>> {
        Ok(match self.number()? {
            Some(Number::Int(value)) => Some(value),
            Some(Number::UInt(value)) => i64::try_from(value).ok(),
            Some(Number::Float(value)) => Some(value as i64),
            None => None,
        })
    }

    /// Like [`Self::as_i64`], for a number that is not negative.
    pub fn as_u64(&self) -> Read<Option<u64>> {
        Ok(match self.number()? {
            Some(Number::Int(value)) => u64::try_from(value).ok(),
            Some(Number::UInt(value)) => Some(value),
            Some(Number::Float(value)) => Some(value as u64),
            None => None,
        })
    }

    /// The value of a number or a bool.
    pub fn as_f64(&self) -> Read<Option<f64>> {
        Ok(self.number()?.map(|number| match number {
            Number::Int(value) => value as f64,
            Number::UInt(value) => value as f64,
            Number::Float(value) => value,
        }))
    }

    pub fn as_bool(&self) -> Read<Option<bool>> {
        match self.ty {
            FlexType::Bool => Ok(Some(
                self.unsigned_at(self.position, self.parent_width)? != 0,
            )),
            _ => Ok(None),
        }
    }

    /// The bytes of a string, a key or a blob. A string is not always UTF-8.
    pub fn as_bytes(&self) -> Read<Option<&'a [u8]>> {
        match self.ty {
            FlexType::Key => {
                let start = self.target()?;
                let rest = self.buffer.get(start..).unwrap_or_default();
                let length = rest
                    .iter()
                    .position(|&byte| byte == 0)
                    .ok_or(FlexBufferError::Corrupt("a key does not end"))?;
                Ok(Some(&rest[..length]))
            }
            FlexType::String | FlexType::Blob => {
                let start = self.target()?;
                let length = self.size_before(start)?;
                let data = self.bytes_at(start, length)?;
                if self.ty == FlexType::String {
                    // Upstream needs the zero byte behind it.
                    self.bytes_at(start + length, 1)?;
                }
                Ok(Some(data))
            }
            _ => Ok(None),
        }
    }

    /// The number of elements of a vector or map, and 0 for all other values.
    pub fn len(&self) -> Read<usize> {
        match self.ty.elements() {
            Some((_, Some(length))) => Ok(length),
            Some((_, None)) => self.size_before(self.target()?),
            None if matches!(self.ty, FlexType::Vector | FlexType::Map) => {
                self.size_before(self.target()?)
            }
            None => Ok(0),
        }
    }

    pub fn is_empty(&self) -> Read<bool> {
        Ok(self.len()? == 0)
    }

    /// An element of a vector, or a value of a map in the order of its keys.
    pub fn index(&self, index: usize) -> Read<Option<Self>> {
        let length = self.len()?;
        if index >= length {
            return Ok(None);
        }
        let start = self.target()?;
        let data = self.bytes_at(start, length.saturating_mul(self.width))?;
        let position = start + index * self.width;
        let element = match self.ty.elements() {
            Some((element, _)) => Self {
                position,
                parent_width: self.width,
                width: 1,
                ty: element,
                ..*self
            },
            None => {
                let types = self.bytes_at(start + data.len(), length)?;
                Self::new(self.buffer, position, self.width, types[index])?
            }
        };
        Ok(Some(element))
    }

    /// The keys of a map, as a vector in the order of the values.
    pub fn keys(&self) -> Read<Option<Self>> {
        if self.ty != FlexType::Map {
            return Ok(None);
        }
        let start = self.target()?;
        let position = start
            .checked_sub(3 * self.width)
            .ok_or(FlexBufferError::Corrupt("a map has no keys"))?;
        let width = self.unsigned_at(position + self.width, self.width)?;
        if !matches!(width, 1 | 2 | 4 | 8) {
            return Err(FlexBufferError::Corrupt("the keys have an invalid width"));
        }
        Ok(Some(Self {
            position,
            parent_width: self.width,
            width: width as usize,
            ty: FlexType::VectorKey,
            ..*self
        }))
    }

    /// The value of `key` in a map.
    pub fn get(&self, key: &str) -> Read<Option<Self>> {
        let Some(keys) = self.keys()? else {
            return Ok(None);
        };
        let (mut low, mut high) = (0, keys.len()?);
        while low < high {
            let middle = low + (high - low) / 2;
            let found = keys.index(middle)?.map(|found| found.as_bytes());
            let found = found.transpose()?.flatten().unwrap_or_default();
            match found.cmp(key.as_bytes()) {
                std::cmp::Ordering::Less => low = middle + 1,
                std::cmp::Ordering::Greater => high = middle,
                std::cmp::Ordering::Equal => return self.index(middle),
            }
        }
        Ok(None)
    }

    /// Write the value like JSON, as upstream's `ToString` does: `nan`, `inf`
    /// and bytes that are not UTF-8 (`\xNN`) are not JSON.
    pub fn to_text(&self, options: &TextOptions) -> Read<String> {
        let mut writer = TextWriter {
            options,
            output: String::new(),
            values: 0,
        };
        writer.value(self, 0)?;
        Ok(writer.output)
    }

    fn number(&self) -> Read<Option<Number>> {
        let (position, width) = match self.ty {
            FlexType::IndirectInt | FlexType::IndirectUInt | FlexType::IndirectFloat => {
                (self.target()?, self.width)
            }
            _ => (self.position, self.parent_width),
        };
        Ok(match self.ty {
            FlexType::Int | FlexType::IndirectInt => {
                Some(Number::Int(self.signed_at(position, width)?))
            }
            FlexType::UInt | FlexType::IndirectUInt | FlexType::Bool => {
                Some(Number::UInt(self.unsigned_at(position, width)?))
            }
            FlexType::Float | FlexType::IndirectFloat => {
                let bits = self.unsigned_at(position, width)?;
                Some(Number::Float(match width {
                    8 => f64::from_bits(bits),
                    4 => f64::from(f32::from_bits(bits as u32)),
                    // Upstream has no narrow floats, and reads an integer.
                    _ => self.signed_at(position, width)? as f64,
                }))
            }
            _ => None,
        })
    }

    /// Follow the offset to the data, which are in front of it.
    fn target(&self) -> Read<usize> {
        let offset = self.unsigned_at(self.position, self.parent_width)?;
        let target = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.position.checked_sub(offset))
            .ok_or(FlexBufferError::Corrupt("an offset leads out of it"))?;
        if !target.is_multiple_of(self.width) {
            return Err(FlexBufferError::Corrupt("a value is not aligned"));
        }
        Ok(target)
    }

    /// The size in front of a vector, string or blob.
    fn size_before(&self, start: usize) -> Read<usize> {
        let position = start
            .checked_sub(self.width)
            .ok_or(FlexBufferError::Corrupt("a vector has no size"))?;
        usize::try_from(self.unsigned_at(position, self.width)?)
            .map_err(|_| FlexBufferError::Corrupt("a vector is too long"))
    }

    fn bytes_at(&self, position: usize, length: usize) -> Read<&'a [u8]> {
        position
            .checked_add(length)
            .and_then(|end| self.buffer.get(position..end))
            .ok_or(FlexBufferError::Corrupt("a value ends outside of it"))
    }

    fn unsigned_at(&self, position: usize, width: usize) -> Read<u64> {
        let bytes = self.bytes_at(position, width)?;
        Ok(bytes
            .iter()
            .rev()
            .fold(0, |value, &byte| value << 8 | u64::from(byte)))
    }

    fn signed_at(&self, position: usize, width: usize) -> Read<i64> {
        let unused = 64 - 8 * width as u32;
        Ok((self.unsigned_at(position, width)? << unused) as i64 >> unused)
    }
}

enum Number {
    Int(i64),
    UInt(u64),
    Float(f64),
}

struct TextWriter<'o> {
    options: &'o TextOptions,
    output: String,
    values: usize,
}

impl TextWriter<'_> {
    fn value(&mut self, value: &Reference, depth: usize) -> Read<()> {
        self.values += 1;
        if self.values > MAX_WRITTEN_VALUES {
            return Err(FlexBufferError::TooLarge);
        }
        // The root has depth 0, so this allows `MAX_DEPTH` nested vectors.
        if depth > MAX_DEPTH {
            return Err(FlexBufferError::TooDeep);
        }
        match value.ty {
            FlexType::Null => self.output.push_str("null"),
            FlexType::Bool => {
                let is_true = value.as_bool()?.unwrap_or_default();
                self.output.push_str(if is_true { "true" } else { "false" });
            }
            FlexType::Key => {
                let is_quoted = self.options.quote_keys;
                self.key(value.as_bytes()?.unwrap_or_default(), is_quoted);
            }
            FlexType::String => {
                let text = value.as_bytes()?.unwrap_or_default();
                self.quoted(text, self.options.natural_utf8);
            }
            FlexType::Blob => self.quoted(value.as_bytes()?.unwrap_or_default(), false),
            FlexType::Map => self.map(value, depth)?,
            _ => match value.number()? {
                Some(Number::Int(number)) => self.output.push_str(&number.to_string()),
                Some(Number::UInt(number)) => self.output.push_str(&number.to_string()),
                Some(Number::Float(number)) => self.output.push_str(&float_text(number)),
                None => self.vector(value, depth)?,
            },
        }
        Ok(())
    }

    fn quoted(&mut self, bytes: &[u8], natural_utf8: bool) {
        // Never `None`, since all bytes are allowed.
        let text = escape_string(bytes, true, natural_utf8).unwrap_or_default();
        self.output.push_str(&text);
    }

    fn key(&mut self, key: &[u8], is_quoted: bool) {
        match std::str::from_utf8(key) {
            Ok(text) if !is_quoted => self.output.push_str(text),
            _ => self.quoted(key, self.options.natural_utf8),
        }
    }

    fn map(&mut self, map: &Reference, depth: usize) -> Read<()> {
        let keys = map
            .keys()?
            .ok_or(FlexBufferError::Corrupt("a map has no keys"))?;
        let length = keys.len()?;
        self.output.push('{');
        self.output.push_str(self.separator());
        for index in 0..length {
            let key = keys.index(index)?.map(|key| key.as_bytes());
            let key = key.transpose()?.flatten().unwrap_or_default();
            let value = map
                .index(index)?
                .ok_or(FlexBufferError::Corrupt("a map has less values than keys"))?;
            self.indent(depth + 1);
            // Upstream always escapes the characters of map keys.
            if self.options.quote_keys || !is_identifier(key) {
                self.quoted(key, false);
            } else {
                self.key(key, false);
            }
            self.output.push_str(": ");
            self.value(&value, depth + 1)?;
            if index + 1 < length {
                self.output.push(',');
                self.output.push_str(self.separator());
            } else if self.options.indent.is_some() {
                self.output.push('\n');
            }
        }
        if self.options.indent.is_none() {
            self.output.push(' ');
        }
        self.indent(depth);
        self.output.push('}');
        Ok(())
    }

    fn vector(&mut self, vector: &Reference, depth: usize) -> Read<()> {
        self.output.push('[');
        self.output.push_str(self.separator());
        for index in 0..vector.len()? {
            if index > 0 {
                self.output.push(',');
                self.output.push_str(self.separator());
            }
            self.indent(depth + 1);
            let element = vector
                .index(index)?
                .ok_or(FlexBufferError::Corrupt("a vector is too short"))?;
            self.value(&element, depth + 1)?;
        }
        self.output.push_str(self.separator());
        self.indent(depth);
        self.output.push(']');
        Ok(())
    }

    fn separator(&self) -> &'static str {
        if self.options.indent.is_some() {
            "\n"
        } else {
            " "
        }
    }

    fn indent(&mut self, depth: usize) {
        if let Some(indent) = &self.options.indent {
            self.output.push_str(&indent.repeat(depth));
        }
    }
}

fn is_identifier(key: &[u8]) -> bool {
    let is_start = |byte: &u8| byte.is_ascii_alphabetic() || *byte == b'_';
    key.first().is_some_and(is_start)
        && key
            .iter()
            .all(|byte| is_start(byte) || byte.is_ascii_digit())
}

/// Upstream's `NumToString`: at most 12 digits after the point, and at least
/// one.
fn float_text(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return value.to_string();
    }
    let text = format!("{value:.12}");
    let trimmed = text.trim_end_matches('0');
    if trimmed.ends_with('.') {
        format!("{trimmed}0")
    } else {
        trimmed.to_string()
    }
}
