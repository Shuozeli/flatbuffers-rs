//! FlatBuffers JSON text parsing and formatting.

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::source::{group_name, MARK};

/// Parse strict JSON or the relaxed JSON syntax accepted by `flatc`.
///
/// A field that is set twice in one object is an error.
pub fn parse_json_text(source: &str, strict: bool) -> Result<Value, String> {
    let parsed: Result<UniqueKeys, _> = if strict {
        serde_json::from_str(source)
    } else {
        serde_json::from_str(&normalize_relaxed_json(source)?)
    };
    parsed
        .map(|UniqueKeys(value)| value)
        .map_err(|error| error.to_string())
}

/// A JSON value in which no object has the same key twice; `Value` keeps the
/// last one.
struct UniqueKeys(Value);

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueKeysVisitor)
    }
}

struct UniqueKeysVisitor;

impl<'de> Visitor<'de> for UniqueKeysVisitor {
    type Value = UniqueKeys;

    fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
        formatter.write_str("a JSON value")
    }

    fn visit_unit<E: Error>(self) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(Value::Null))
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(value.into()))
    }

    fn visit_i64<E: Error>(self, value: i64) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(value.into()))
    }

    fn visit_u64<E: Error>(self, value: u64) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(value.into()))
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(value.into()))
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<UniqueKeys, E> {
        Ok(UniqueKeys(value.into()))
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<UniqueKeys, A::Error> {
        let mut values = Vec::new();
        while let Some(UniqueKeys(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(UniqueKeys(Value::Array(values)))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<UniqueKeys, A::Error> {
        let mut object = Map::new();
        while let Some((key, UniqueKeys(value))) = map.next_entry::<String, _>()? {
            if object.contains_key(&key) {
                let name = key.trim_start_matches(MARK);
                return Err(A::Error::custom(format!(
                    "field set more than once: {name}"
                )));
            }
            object.insert(key, value);
        }
        Ok(UniqueKeys(Value::Object(object)))
    }
}

/// Format a JSON value using strict JSON or the default `flatc` field style.
/// Characters that are not ASCII are written as they are.
pub fn format_json_text(value: &Value, strict: bool) -> Result<String, String> {
    format_value(value, !strict, &JsonLayout::default(), &|text| {
        serde_json::to_string(text).map_err(|error| error.to_string())
    })
}

/// The white space and punctuation of JSON text.
#[derive(Debug, Clone)]
pub struct JsonLayout {
    /// The number of spaces per level; without it everything is on one line.
    pub indent: Option<usize>,
    /// Also break the line inside of brackets without content, as upstream does.
    pub break_empty: bool,
    /// Without commas, and without the colon of the fields that are groups
    /// because of [`super::JsonOptions::mark_groups`].
    pub protobuf_ascii: bool,
}

impl Default for JsonLayout {
    fn default() -> Self {
        Self {
            indent: Some(2),
            break_empty: false,
            protobuf_ascii: false,
        }
    }
}

/// Format a JSON value with `quote` for all strings, and for the field names
/// unless `bare_names` is set and they need no quotes.
pub(super) fn format_value(
    value: &Value,
    bare_names: bool,
    layout: &JsonLayout,
    quote: &dyn Fn(&str) -> Result<String, String>,
) -> Result<String, String> {
    let mut writer = Writer {
        bare_names,
        layout,
        quote,
        output: String::new(),
    };
    writer.value(value, 0)?;
    Ok(writer.output)
}

fn normalize_relaxed_json(source: &str) -> Result<String, String> {
    let bytes = source.as_bytes();
    let mut output = String::with_capacity(source.len());
    let mut index = 0;

    while index < bytes.len() {
        match bytes[index] {
            b'"' | b'\'' => copy_string(source, &mut index, &mut output)?,
            b'/' if bytes.get(index + 1) == Some(&b'/') => {
                index += 2;
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
            }
            b'/' if bytes.get(index + 1) == Some(&b'*') => {
                index += 2;
                let mut terminated = false;
                while index + 1 < bytes.len() {
                    if bytes[index] == b'*' && bytes[index + 1] == b'/' {
                        index += 2;
                        terminated = true;
                        break;
                    }
                    index += 1;
                }
                if !terminated {
                    return Err("unterminated block comment in JSON input".to_string());
                }
            }
            b',' if next_significant(bytes, index + 1)
                .is_some_and(|next| bytes[next] == b'}' || bytes[next] == b']') =>
            {
                index += 1;
            }
            b'-' | b'+' if starts_special_float(bytes, index + 1) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_identifier_continue(bytes[index]) {
                    index += 1;
                }
                push_quoted(&source[start..index], &mut output)?;
            }
            b'0'..=b'9' | b'-' | b'+' | b'.' => {
                let start = index;
                index += 1;
                while index < bytes.len() && !is_value_delimiter(bytes[index]) {
                    index += 1;
                }
                let token = &source[start..index];
                let literal =
                    number_literal(token).ok_or_else(|| format!("invalid number '{token}'"))?;
                output.push_str(&literal);
            }
            byte if is_identifier_start(byte) => {
                let start = index;
                index += 1;
                while index < bytes.len() && is_identifier_continue(bytes[index]) {
                    index += 1;
                }
                let token = &source[start..index];
                if matches!(token, "true" | "false" | "null") {
                    output.push_str(token);
                } else {
                    push_quoted(token, &mut output)?;
                }
            }
            byte => {
                output.push(byte as char);
                index += 1;
            }
        }
    }

    Ok(output)
}

/// Copy a string in single or double quotes as a JSON string, resolving the
/// escapes that only `flatc` has: `\'` and `\xNN`, a byte of UTF-8.
fn copy_string(source: &str, index: &mut usize, output: &mut String) -> Result<(), String> {
    let bytes = source.as_bytes();
    let quote = bytes[*index];
    *index += 1;
    output.push('"');
    while let Some(&byte) = bytes.get(*index) {
        let start = *index;
        *index += 1;
        match byte {
            _ if byte == quote => {
                output.push('"');
                return Ok(());
            }
            b'"' => output.push_str("\\\""),
            b'\\' if bytes.get(*index) == Some(&b'\'') => {
                *index += 1;
                output.push('\'');
            }
            b'\\' if bytes.get(*index) == Some(&b'x') => {
                *index = start;
                copy_hex_escapes(source, index, output)?;
            }
            b'\\' => {
                // The escaped character may be longer than a byte.
                *index += source[*index..].chars().next().map_or(0, char::len_utf8);
                output.push_str(&source[start..*index]);
            }
            _ => {
                while !source.is_char_boundary(*index) {
                    *index += 1;
                }
                output.push_str(&source[start..*index]);
            }
        }
    }
    Err("unterminated string in JSON input".to_string())
}

/// Copy a run of `\xNN` escapes, which together have to be valid UTF-8.
fn copy_hex_escapes(source: &str, index: &mut usize, output: &mut String) -> Result<(), String> {
    let mut decoded = Vec::new();
    while let Some(rest) = source[*index..].strip_prefix("\\x") {
        let byte = rest
            .get(..2)
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u8::from_str_radix(digits, 16).ok())
            .ok_or("\\x must be followed by 2 hexadecimal digits")?;
        decoded.push(byte);
        *index += 4;
    }
    let text = String::from_utf8(decoded).map_err(|_| "illegal UTF-8 sequence")?;
    for character in text.chars() {
        match character {
            '"' | '\\' => output.extend(['\\', character]),
            '\0'..='\x1f' => output.push_str(&format!("\\u{:04x}", character as u32)),
            _ => output.push(character),
        }
    }
    Ok(())
}

fn next_significant(bytes: &[u8], mut index: usize) -> Option<usize> {
    loop {
        while bytes.get(index).is_some_and(u8::is_ascii_whitespace) {
            index += 1;
        }
        if bytes.get(index) == Some(&b'/') && bytes.get(index + 1) == Some(&b'/') {
            index += 2;
            while index < bytes.len() && bytes[index] != b'\n' {
                index += 1;
            }
            continue;
        }
        if bytes.get(index) == Some(&b'/') && bytes.get(index + 1) == Some(&b'*') {
            index += 2;
            while index + 1 < bytes.len() && !(bytes[index] == b'*' && bytes[index + 1] == b'/') {
                index += 1;
            }
            index = (index + 2).min(bytes.len());
            continue;
        }
        return (index < bytes.len()).then_some(index);
    }
}

fn starts_special_float(bytes: &[u8], index: usize) -> bool {
    bytes
        .get(index..)
        .is_some_and(|tail| tail.starts_with(b"inf") || tail.starts_with(b"nan"))
}

fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_identifier_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.')
}

fn is_value_delimiter(byte: u8) -> bool {
    byte.is_ascii_whitespace() || matches!(byte, b',' | b']' | b'}' | b':')
}

/// The JSON literal for a number as `flatc` writes it: with a leading `+`, with
/// no digits on one side of the point, or in hexadecimal. A value that no `f64`
/// holds becomes the string "inf" or "-inf". `None` if it is not a number.
pub(super) fn number_literal(token: &str) -> Option<String> {
    let (sign, digits) = match token.strip_prefix('-') {
        Some(rest) => ("-", rest),
        None => ("", token.strip_prefix('+').unwrap_or(token)),
    };
    if let "nan" | "inf" | "infinity" = digits {
        let name = if digits == "nan" { "nan" } else { "inf" };
        return Some(format!("\"{sign}{name}\""));
    }
    if let Some(hex) = digits.strip_prefix("0x").or(digits.strip_prefix("0X")) {
        if hex.contains(['.', 'p', 'P']) {
            return Some(format!("{sign}{:?}", hexadecimal_float(hex)?));
        }
        let valid = !hex.is_empty() && hex.bytes().all(|byte| byte.is_ascii_hexdigit());
        let magnitude = u128::from_str_radix(hex, 16).ok().filter(|_| valid)?;
        return Some(format!("{sign}{magnitude}"));
    }

    let (mantissa, exponent) = match digits.find(['e', 'E']) {
        Some(at) => (&digits[..at], &digits[at..]),
        None => (digits, ""),
    };
    let (whole, fraction) = match mantissa.split_once('.') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (mantissa, None),
    };
    let is_digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    if !is_digits(whole) || !fraction.is_none_or(is_digits) {
        return None;
    }
    if whole.is_empty() && fraction.is_none_or(str::is_empty) {
        return None;
    }
    if !exponent.is_empty() {
        let power = exponent[1..].trim_start_matches(['+', '-']);
        if power.is_empty() || !is_digits(power) || exponent.len() - power.len() > 2 {
            return None;
        }
    }
    let whole = if whole.is_empty() { "0" } else { whole };
    let fraction = match fraction {
        None => String::new(),
        Some("") => ".0".to_string(),
        Some(fraction) => format!(".{fraction}"),
    };
    let literal = format!("{sign}{whole}{fraction}{exponent}");
    if literal.parse::<f64>().is_ok_and(f64::is_infinite) {
        return Some(format!("\"{sign}inf\""));
    }
    Some(literal)
}

/// The value of `1.8p3`, which is 1.5 * 2^3. The exponent is not optional.
fn hexadecimal_float(text: &str) -> Option<f64> {
    let (mantissa, exponent) = text.split_once(['p', 'P'])?;
    let exponent: i32 = exponent.parse().ok()?;
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    let magnitude = u64::from_str_radix(&digits, 16).ok()? as f64;
    let scale = exponent.checked_sub(i32::try_from(fraction.len()).ok()?.checked_mul(4)?)?;
    Some(magnitude * 2f64.powi(scale)).filter(|value| value.is_finite())
}

fn push_quoted(value: &str, output: &mut String) -> Result<(), String> {
    output.push_str(&serde_json::to_string(value).map_err(|error| error.to_string())?);
    Ok(())
}

struct Writer<'a> {
    bare_names: bool,
    layout: &'a JsonLayout,
    quote: &'a dyn Fn(&str) -> Result<String, String>,
    output: String,
}

impl Writer<'_> {
    fn value(&mut self, value: &Value, level: usize) -> Result<(), String> {
        match value {
            Value::Object(object) => {
                self.output.push('{');
                if object.is_empty() && self.layout.break_empty {
                    self.line_break(level);
                }
                for (position, (key, value)) in object.iter().enumerate() {
                    self.start_item(position, level + 1);
                    let (key, is_group) = match group_name(key) {
                        Some(key) => (key, true),
                        None => (key.as_str(), false),
                    };
                    if self.bare_names && is_bare_field_name(key) {
                        self.output.push_str(key);
                    } else {
                        self.output.push_str(&(self.quote)(key)?);
                    }
                    if !(is_group && self.layout.protobuf_ascii) {
                        self.output.push(':');
                    }
                    self.output.push(' ');
                    self.value(value, level + 1)?;
                }
                if !object.is_empty() {
                    self.line_break(level);
                }
                self.output.push('}');
            }
            Value::Array(values) => {
                self.output.push('[');
                if values.is_empty() && self.layout.break_empty {
                    self.line_break(0);
                    self.line_break(level);
                }
                for (position, value) in values.iter().enumerate() {
                    self.start_item(position, level + 1);
                    self.value(value, level + 1)?;
                }
                if !values.is_empty() {
                    self.line_break(level);
                }
                self.output.push(']');
            }
            Value::String(text) => self.output.push_str(&(self.quote)(text)?),
            _ => {
                let text = serde_json::to_string(value).map_err(|error| error.to_string())?;
                self.output.push_str(&text);
            }
        }
        Ok(())
    }

    fn start_item(&mut self, position: usize, level: usize) {
        if position > 0 && !self.layout.protobuf_ascii {
            self.output.push(',');
        }
        self.line_break(level);
    }

    fn line_break(&mut self, level: usize) {
        if let Some(indent) = self.layout.indent {
            self.output.push('\n');
            self.output.extend(std::iter::repeat_n(' ', indent * level));
        }
    }
}

fn is_bare_field_name(value: &str) -> bool {
    let mut bytes = value.bytes();
    bytes.next().is_some_and(is_identifier_start) && bytes.all(is_identifier_continue)
}

#[cfg(test)]
mod tests {
    use super::{format_json_text, parse_json_text};
    use serde_json::json;

    #[test]
    fn relaxed_parser_accepts_flatc_text_syntax() {
        // Arrange
        let source = r#"{
          // line comment
          name: "英雄",
          color: Green,
          values: [1e3, 0x10,],
          /* block comment */
        }"#;

        // Act
        let parsed = parse_json_text(source, false).unwrap();

        // Assert
        assert_eq!(
            parsed,
            json!({"name": "英雄", "color": "Green", "values": [1000.0, 16]})
        );
    }

    #[test]
    fn strict_parser_rejects_relaxed_syntax() {
        // Arrange
        let source = "{ name: \"hero\", }";

        // Act
        let parsed = parse_json_text(source, true);

        // Assert
        assert!(parsed.is_err());
    }

    #[test]
    fn formatter_switches_field_name_style() {
        // Arrange
        let value = json!({"name": "hero", "nested": {"value": 1}});

        // Act
        let relaxed = format_json_text(&value, false).unwrap();
        let strict = format_json_text(&value, true).unwrap();

        // Assert
        assert!(relaxed.contains("name: \"hero\""));
        assert!(!relaxed.contains("\"name\":"));
        assert!(strict.contains("\"name\": \"hero\""));
    }
}
