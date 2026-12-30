//! JSON text with what a `serde_json::Value` cannot hold: strings that are not
//! UTF-8, and the exact text of FlexBuffers. The first character of a string
//! marks these; it is one that Unicode sets aside for such internal use.

use std::borrow::Cow;
use std::collections::HashSet;

use crate::schema::resolved::ResolvedSchema;
use serde_json::Value;

use super::text::{format_value, parse_json_text, JsonLayout};
use crate::flexbuffers::{parse_value, FlexBufferError};
use crate::idl_lexer::{escape_string, Lexer, Token};

pub(super) const MARK: char = '\u{FDD0}';
/// Follows the mark: every other character stands for one byte.
const BYTES: char = 'b';
/// Follows the mark: the rest is written as it is.
const VERBATIM: char = 'v';
/// Follows the mark of a key: the rest is the name of a field with a table,
/// struct or vector.
const GROUP: char = 'g';

/// How `flatc` reads and writes JSON text.
#[derive(Debug, Clone, Default)]
pub struct JsonTextOptions {
    /// Keys need quotes, and there is no trailing comma.
    pub strict: bool,
    /// Write characters that are not ASCII as they are, not as `\uXXXX`.
    pub natural_utf8: bool,
    /// Accept strings that are not UTF-8. Such bytes are written as `\xNN`.
    pub allow_non_utf8: bool,
    /// The names of all fields with the attribute `flexbuffer`, from
    /// [`flexbuffer_fields`]. Only with these, every number is converted as
    /// upstream does it.
    pub flexbuffer_fields: HashSet<String>,
}

/// The names of the fields of `schema` that hold a FlexBuffer.
pub fn flexbuffer_fields(schema: &ResolvedSchema) -> HashSet<String> {
    let fields = schema.objects.iter().flat_map(|object| &object.fields);
    fields
        .filter(|field| {
            let attributes = field.attributes.as_ref();
            attributes.is_some_and(|attributes| attributes.has("flexbuffer"))
        })
        .map(|field| field.name.clone())
        .collect()
}

/// Read JSON text for [`super::json_to_binary_with_opts`]. The result is only
/// meant for that function, since it may contain marked strings.
pub fn parse_json_source(source: &[u8], options: &JsonTextOptions) -> Result<Value, String> {
    let rewritten = if options.allow_non_utf8 || !options.flexbuffer_fields.is_empty() {
        mark_source(source, options)?
    } else {
        Cow::Borrowed(source)
    };
    let text = if options.allow_non_utf8 {
        // What is left of such bytes is in comments.
        String::from_utf8_lossy(&rewritten)
    } else {
        Cow::Borrowed(std::str::from_utf8(&rewritten).map_err(|_| "illegal UTF-8 sequence")?)
    };
    parse_json_text(&text, options.strict)
}

/// Replace strings that are not UTF-8 by marked ones. In front of each field
/// that may hold a FlexBuffer, add one with the converted buffer or the error.
fn mark_source<'s>(source: &'s [u8], options: &JsonTextOptions) -> Result<Cow<'s, [u8]>, String> {
    let quote = |text: &str| serde_json::to_string(text).map_err(|error| error.to_string());
    let mut output = Vec::new();
    let mut copied = 0;
    let mut lexer = Lexer::new(source, options.allow_non_utf8)?;
    while lexer.token != Token::Eof {
        let (start, end) = (lexer.start, lexer.end());
        let is_name = matches!(lexer.token, Token::Identifier | Token::String);
        let text = std::mem::take(&mut lexer.text);
        lexer.next()?;
        if !is_name {
            continue;
        }
        let Ok(name) = std::str::from_utf8(&text) else {
            output.extend(&source[copied..start]);
            output.extend(quote(&mark_bytes(&text))?.bytes());
            copied = end;
            continue;
        };
        if lexer.is(b':') && options.flexbuffer_fields.contains(name) {
            let mut value = lexer.clone();
            let converted = value
                .next()
                .map_err(|error| FlexBufferError::Json(error.into()))
                .and_then(|()| parse_value(&mut value, options.strict));
            let converted = match converted {
                Ok(buffer) => mark_bytes(&buffer),
                Err(error) => error.to_string(),
            };
            output.extend(&source[copied..start]);
            let key = quote(&flexbuffer_key(name))?;
            output.extend(format!("{key}:{},", quote(&converted)?).bytes());
            copied = start;
        }
    }
    if copied == 0 && output.is_empty() {
        return Ok(Cow::Borrowed(source));
    }
    output.extend(&source[copied..]);
    Ok(Cow::Owned(output))
}

/// Write a value from [`super::binary_to_json`] as `flatc` does, with a line
/// break at the end.
pub fn format_json(value: &Value, options: &JsonTextOptions) -> Result<String, String> {
    let mut output = format_json_with_layout(value, options, &JsonLayout::default())?;
    output.push('\n');
    Ok(output)
}

/// Like [`format_json`], without the line break at the end.
pub fn format_json_with_layout(
    value: &Value,
    options: &JsonTextOptions,
    layout: &JsonLayout,
) -> Result<String, String> {
    format_value(value, !options.strict, layout, &|text| {
        if let Some(text) = marked(text, VERBATIM) {
            return Ok(text.to_string());
        }
        escape_string(&string_bytes(text), true, options.natural_utf8)
            .ok_or_else(|| "illegal UTF-8 sequence".to_string())
    })
}

pub(super) fn mark_group(name: &str) -> String {
    format!("{MARK}{GROUP}{name}")
}

/// The name of a field that is marked as a group.
pub(super) fn group_name(key: &str) -> Option<&str> {
    marked(key, GROUP)
}

/// The key next to `name` that has the converted FlexBuffer.
pub(super) fn flexbuffer_key(name: &str) -> String {
    format!("{MARK}{name}")
}

pub(super) fn is_marked(key: &str) -> bool {
    key.starts_with(MARK)
}

fn marked(text: &str, kind: char) -> Option<&str> {
    text.strip_prefix(MARK)?.strip_prefix(kind)
}

pub(super) fn mark_verbatim(text: &str) -> String {
    format!("{MARK}{VERBATIM}{text}")
}

pub(super) fn mark_bytes(bytes: &[u8]) -> String {
    let characters = bytes.iter().copied().map(char::from);
    [MARK, BYTES].into_iter().chain(characters).collect()
}

/// The bytes that `text` stands for, if it is marked as such.
pub(super) fn marked_bytes(text: &str) -> Option<Vec<u8>> {
    let characters = marked(text, BYTES)?.chars();
    characters
        .map(|character| u8::try_from(character).ok())
        .collect()
}

/// The bytes of a string that may be marked.
pub(super) fn string_bytes(text: &str) -> Cow<'_, [u8]> {
    match marked_bytes(text) {
        Some(bytes) => Cow::Owned(bytes),
        None => Cow::Borrowed(text.as_bytes()),
    }
}
