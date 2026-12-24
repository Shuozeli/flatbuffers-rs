mod decoder;
mod encoder;
pub mod error;
mod flexbuffer;
mod source;
mod text;
mod typed;

pub use crate::idl_lexer::escape_string;
pub use decoder::{binary_to_json, object_to_json, JsonOptions};
pub use encoder::{json_to_binary, json_to_binary_with_opts, root_json_to_binary, EncoderOptions};
pub use error::JsonError;
pub use source::{
    flexbuffer_fields, format_json, format_json_with_layout, parse_json_source, JsonTextOptions,
};
pub use text::{format_json_text, parse_json_text, JsonLayout};
pub use typed::{read_typed_json, TypedJson, TypedJsonOptions};
