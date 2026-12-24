//! FlexBuffers: binary data that needs no schema. A port of the parts of
//! upstream's `flexbuffers.h` and `idl_parser.cpp` (Apache-2.0) that convert
//! them from and to JSON. The buffers are the same as those of `flatc`.

mod builder;
mod json;
mod reader;
#[cfg(test)]
mod tests;

pub use builder::{BitWidth, Builder, Value};
pub(crate) use json::parse_value;
pub use json::{json_to_flexbuffer, read_json, JsonBuilder};
pub use reader::{Reference, TextOptions};

/// The deepest nesting of vectors and maps.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum FlexBufferError {
    #[error("the FlexBuffer is damaged: {0}")]
    Corrupt(&'static str),

    #[error("the FlexBuffer has vectors nested deeper than {MAX_DEPTH} levels")]
    TooDeep,

    #[error("the FlexBuffer refers to the same data too often to write all of it")]
    TooLarge,

    #[error("the FlexBuffer cannot be built: {0}")]
    Build(&'static str),

    #[error("{0}")]
    Json(String),
}

/// The types that a value can have, with their numbers in the buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum FlexType {
    Null = 0,
    Int = 1,
    UInt = 2,
    Float = 3,
    Key = 4,
    String = 5,
    IndirectInt = 6,
    IndirectUInt = 7,
    IndirectFloat = 8,
    Map = 9,
    Vector = 10,
    VectorInt = 11,
    VectorUInt = 12,
    VectorFloat = 13,
    VectorKey = 14,
    /// Read as keys, since the width of the string sizes is not known.
    VectorString = 15,
    VectorInt2 = 16,
    VectorUInt2 = 17,
    VectorFloat2 = 18,
    VectorInt3 = 19,
    VectorUInt3 = 20,
    VectorFloat3 = 21,
    VectorInt4 = 22,
    VectorUInt4 = 23,
    VectorFloat4 = 24,
    Blob = 25,
    Bool = 26,
    VectorBool = 36,
}

impl FlexType {
    const ALL: [Self; 28] = [
        Self::Null,
        Self::Int,
        Self::UInt,
        Self::Float,
        Self::Key,
        Self::String,
        Self::IndirectInt,
        Self::IndirectUInt,
        Self::IndirectFloat,
        Self::Map,
        Self::Vector,
        Self::VectorInt,
        Self::VectorUInt,
        Self::VectorFloat,
        Self::VectorKey,
        Self::VectorString,
        Self::VectorInt2,
        Self::VectorUInt2,
        Self::VectorFloat2,
        Self::VectorInt3,
        Self::VectorUInt3,
        Self::VectorFloat3,
        Self::VectorInt4,
        Self::VectorUInt4,
        Self::VectorFloat4,
        Self::Blob,
        Self::Bool,
        Self::VectorBool,
    ];

    fn from_number(number: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|&ty| ty as u8 == number)
    }

    /// Stored in place, not as an offset.
    fn is_inline(self) -> bool {
        matches!(
            self,
            Self::Null | Self::Int | Self::UInt | Self::Float | Self::Bool
        )
    }

    /// The type of the elements of a typed vector, and its length if that is
    /// part of the type.
    fn elements(self) -> Option<(Self, Option<usize>)> {
        Some(match self {
            Self::VectorInt => (Self::Int, None),
            Self::VectorUInt => (Self::UInt, None),
            Self::VectorFloat => (Self::Float, None),
            Self::VectorKey | Self::VectorString => (Self::Key, None),
            Self::VectorBool => (Self::Bool, None),
            Self::VectorInt2 => (Self::Int, Some(2)),
            Self::VectorUInt2 => (Self::UInt, Some(2)),
            Self::VectorFloat2 => (Self::Float, Some(2)),
            Self::VectorInt3 => (Self::Int, Some(3)),
            Self::VectorUInt3 => (Self::UInt, Some(3)),
            Self::VectorFloat3 => (Self::Float, Some(3)),
            Self::VectorInt4 => (Self::Int, Some(4)),
            Self::VectorUInt4 => (Self::UInt, Some(4)),
            Self::VectorFloat4 => (Self::Float, Some(4)),
            _ => return None,
        })
    }

    /// The typed vector of `length` or, if `None`, any number of elements.
    fn typed_vector(self, length: Option<usize>) -> Option<Self> {
        if self == Self::String && length.is_none() {
            return Some(Self::VectorString);
        }
        Self::ALL
            .into_iter()
            .filter(|&ty| ty != Self::VectorString)
            .find(|ty| ty.elements() == Some((self, length)))
    }
}
