//! Fields with the attribute `flexbuffer`: a byte vector that holds a
//! FlexBuffer, and is a normal value in JSON.

use serde_json::{Map, Value};

use super::decoder::float_to_json;
use super::error::JsonError;
use super::source::{flexbuffer_key, mark_bytes, mark_verbatim, marked_bytes, string_bytes};
use super::JsonOptions;
use crate::flexbuffers::{Builder, FlexBufferError, FlexType, Reference, TextOptions};

fn error(field_name: &str, source: FlexBufferError) -> JsonError {
    JsonError::FlexBuffer {
        field_name: field_name.to_string(),
        source,
    }
}

/// The FlexBuffer for the field `name` of `object`.
pub(super) fn encode_flexbuffer(
    object: &Map<String, Value>,
    name: &str,
) -> Result<Vec<u8>, JsonError> {
    if let Some(Value::String(converted)) = object.get(&flexbuffer_key(name)) {
        return marked_bytes(converted)
            .ok_or_else(|| error(name, FlexBufferError::Json(converted.clone())));
    }
    let mut builder = Builder::new();
    let root = object.get(name).unwrap_or(&Value::Null);
    add_value(&mut builder, root)
        .and_then(|()| builder.finish())
        .map_err(|source| error(name, source))
}

/// `Value` limits the nesting, so this needs no check.
fn add_value(builder: &mut Builder, value: &Value) -> Result<(), FlexBufferError> {
    match value {
        Value::Null => builder.null(),
        Value::Bool(value) => builder.bool(*value),
        Value::Number(number) => match (number.as_i64(), number.as_u64()) {
            (Some(value), _) => builder.int(value),
            (None, Some(value)) => builder.uint(value),
            (None, None) => builder.double(number.as_f64().unwrap_or(f64::NAN)),
        },
        Value::String(text) => builder.string(&string_bytes(text)),
        Value::Array(values) => {
            let start = builder.start();
            for value in values {
                add_value(builder, value)?;
            }
            builder.end_vector(start)?;
        }
        Value::Object(object) => {
            let start = builder.start();
            for (key, value) in object {
                builder.key(key.as_bytes());
                add_value(builder, value)?;
            }
            builder.end_map(start)?;
        }
    }
    Ok(())
}

pub(super) fn decode_flexbuffer(
    bytes: &[u8],
    name: &str,
    options: &JsonOptions,
) -> Result<Value, JsonError> {
    let failed = |source| error(name, source);
    let root = Reference::root(bytes).map_err(failed)?;
    // Also checks that the buffer is not too deep or too large.
    let text = root
        .to_text(&TextOptions {
            quote_keys: options.strict_json,
            ..TextOptions::default()
        })
        .map_err(failed)?;
    if options.verbatim_flexbuffers {
        return Ok(Value::String(mark_verbatim(&text)));
    }
    to_value(&root, options.allow_non_utf8).map_err(failed)
}

fn to_value(reference: &Reference, allow_non_utf8: bool) -> Result<Value, FlexBufferError> {
    let text = |bytes: &[u8]| match std::str::from_utf8(bytes) {
        Ok(text) => Ok(text.to_string()),
        Err(_) if allow_non_utf8 => Ok(mark_bytes(bytes)),
        Err(_) => Err(FlexBufferError::Corrupt("a string is not UTF-8")),
    };
    if let Some(bytes) = reference.as_bytes()? {
        return text(bytes).map(Value::String);
    }
    if let Some(value) = reference.as_bool()? {
        return Ok(value.into());
    }
    if let Some(value) = reference.as_f64()? {
        let is_float = matches!(
            reference.flex_type(),
            FlexType::Float | FlexType::IndirectFloat
        );
        return Ok(match (reference.as_i64()?, reference.as_u64()?) {
            _ if is_float => float_to_json(value),
            (Some(value), _) => value.into(),
            (None, Some(value)) => value.into(),
            (None, None) => Value::Null,
        });
    }
    let element = |index| {
        reference.index(index)?.map_or(Ok(Value::Null), |element| {
            to_value(&element, allow_non_utf8)
        })
    };
    if let Some(keys) = reference.keys()? {
        let mut object = Map::new();
        for index in 0..keys.len()? {
            let key = keys.index(index)?.map(|key| key.as_bytes()).transpose()?;
            object.insert(text(key.flatten().unwrap_or_default())?, element(index)?);
        }
        return Ok(Value::Object(object));
    }
    if reference.is_null() {
        return Ok(Value::Null);
    }
    (0..reference.len()?).map(element).collect()
}
