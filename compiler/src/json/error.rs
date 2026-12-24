use flatc_rs_schema::buf_reader::BoundsError;

#[derive(Debug, thiserror::Error)]
pub enum JsonError {
    #[error("invalid resolved schema: {0}")]
    Schema(#[from] flatc_rs_schema::resolved::ResolveError),

    // -- Decoder errors (binary -> JSON) --
    #[error("buffer too small: need {need} bytes at offset {offset}, have {buf_len}")]
    OutOfBounds {
        offset: usize,
        need: usize,
        buf_len: usize,
    },

    #[error("root type '{name}' not found in schema")]
    RootTypeNotFound { name: String },

    #[error("root type '{name}' is ambiguous; use one of: {}", candidates.join(", "))]
    AmbiguousRootType {
        name: String,
        candidates: Vec<String>,
    },

    #[error("object index {index} out of range (have {count} objects)")]
    ObjectIndexOutOfRange { index: usize, count: usize },

    #[error("enum index {index} out of range (have {count} enums)")]
    EnumIndexOutOfRange { index: usize, count: usize },

    #[error("depth exceeded maximum of {max}")]
    MaxDepthExceeded { max: usize },

    #[error("integer overflow while decoding {context}")]
    ArithmeticOverflow { context: String },

    #[error("vector has {count} elements, exceeding configured limit of {max}")]
    VectorElementLimitExceeded { count: usize, max: usize },

    #[error("failed to reserve JSON storage for {count} vector elements")]
    VectorAllocationFailed { count: usize },

    #[error("buffer identifier mismatch: expected '{expected}', found '{actual}'")]
    FileIdentifierMismatch { expected: String, actual: String },

    #[error("field '{field_name}' has a string that is not valid UTF-8")]
    InvalidUtf8 { field_name: String },

    #[error("unknown enum value {value} for the type of the union field '{field_name}'")]
    UnknownUnionType { field_name: String, value: i64 },

    #[error("nested_flatbuffer type '{type_name}' of field '{field_name}' is not a known table")]
    UnknownNestedType {
        field_name: String,
        type_name: String,
    },

    #[error("field '{field_name}': {source}")]
    FlexBuffer {
        field_name: String,
        source: crate::flexbuffers::FlexBufferError,
    },

    // -- Encoder errors (JSON -> binary) --
    #[error(
        "cannot parse nested_flatbuffer '{field_name}' as bytes unless --json-nested-bytes is set"
    )]
    NestedBytes { field_name: String },

    #[error("expected JSON object for table/struct '{type_name}', got {actual}")]
    ExpectedObject { type_name: String, actual: String },

    #[error("expected JSON array for vector field '{field_name}', got {actual}")]
    ExpectedArray { field_name: String, actual: String },

    #[error("expected JSON number for field '{field_name}' ({base_type}), got {actual}")]
    ExpectedNumber {
        field_name: String,
        base_type: String,
        actual: String,
    },

    #[error("expected JSON string for field '{field_name}', got {actual}")]
    ExpectedString { field_name: String, actual: String },

    #[error("unknown field '{field_name}' in table '{type_name}'")]
    UnknownField {
        type_name: String,
        field_name: String,
    },

    #[error("required field '{field_name}' is missing from table '{type_name}'")]
    MissingRequiredField {
        type_name: String,
        field_name: String,
    },

    #[error("unknown enum value '{value}' for enum '{enum_name}'")]
    UnknownEnumValue { enum_name: String, value: String },

    #[error("unknown hash '{algorithm}' for field '{field_name}' ({base_type})")]
    UnknownHash {
        field_name: String,
        algorithm: String,
        base_type: String,
    },

    #[error("union field '{field_name}' requires companion '{field_name}_type' field")]
    MissingUnionType { field_name: String },

    #[error("struct field '{field_name}' is missing in JSON (structs require all fields)")]
    MissingStructField { field_name: String },

    #[error("fixed array field '{field_name}' requires {expected} elements, got {actual}")]
    FixedArrayLength {
        field_name: String,
        expected: usize,
        actual: usize,
    },

    #[error(
        "union vector field '{field_name}' has {value_count} values but {type_count} discriminants"
    )]
    UnionVectorLengthMismatch {
        field_name: String,
        type_count: usize,
        value_count: usize,
    },

    #[error("vector field '{field_name}' has elements of unsupported type {base_type}")]
    UnsupportedElement {
        field_name: String,
        base_type: String,
    },

    #[error("field '{field_name}' has an invalid force_align: {alignment}")]
    InvalidAlignment {
        field_name: String,
        alignment: String,
    },

    #[error("cannot build the buffer: {0}")]
    Build(#[from] crate::flat_builder::BuilderError),

    #[error("missing type index for {context}")]
    MissingTypeIndex { context: String },

    #[error("number out of range for field '{field_name}' ({base_type}): {value}")]
    NumberOutOfRange {
        field_name: String,
        base_type: String,
        value: String,
    },
}

/// Return the JSON type name for error messages.
pub fn json_type_name(v: &serde_json::Value) -> String {
    match v {
        serde_json::Value::Null => "null".to_string(),
        serde_json::Value::Bool(_) => "bool".to_string(),
        serde_json::Value::Number(_) => "number".to_string(),
        serde_json::Value::String(_) => "string".to_string(),
        serde_json::Value::Array(_) => "array".to_string(),
        serde_json::Value::Object(_) => "object".to_string(),
    }
}

impl From<BoundsError> for JsonError {
    fn from(e: BoundsError) -> Self {
        JsonError::OutOfBounds {
            offset: e.offset,
            need: e.size,
            buf_len: e.buf_len,
        }
    }
}
