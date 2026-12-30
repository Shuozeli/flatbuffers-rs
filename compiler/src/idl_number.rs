//! Numbers in schemas and JSON, read and written by the rules of upstream's
//! `util.h` and `idl_parser.cpp` (Apache-2.0).

use crate::idl_lexer::float_constant;
use crate::schema::BaseType;

/// What `strtoll` and `strtod` skip.
const SPACE: [char; 6] = [' ', '\t', '\n', '\r', '\x0B', '\x0C'];

pub(crate) fn is_float(base_type: BaseType) -> bool {
    matches!(
        base_type,
        BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE
    )
}

/// An integer as `strtoll` reads it: with leading spaces, a sign and `0x`. One
/// that is too large for any type is still out of range.
fn integer(text: &str) -> Option<i128> {
    let text = text.trim_start_matches(SPACE);
    let (is_negative, digits) = match text.strip_prefix('-') {
        Some(digits) => (true, digits),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = digits.strip_prefix("0x").or(digits.strip_prefix("0X"));
    let (digits, radix) = hex.map_or((digits, 10), |hex| (hex, 16));
    if digits.is_empty() || !digits.chars().all(|digit| digit.is_digit(radix)) {
        return None;
    }
    let magnitude = i128::from_str_radix(digits, radix).unwrap_or(i128::MAX);
    Some(if is_negative { -magnitude } else { magnitude })
}

/// Read an integer that fits `base_type`, or say what is wrong with it.
pub(crate) fn integer_of(text: &str, base_type: BaseType) -> Result<i128, String> {
    let value = integer(text).ok_or_else(|| format!("invalid number: \"{text}\""))?;
    let (low, high) = limits(base_type);
    if !(low..=high).contains(&value) {
        return Err(format!(
            "invalid number: \"{text}\", constant does not fit [{low}; {high}]"
        ));
    }
    Ok(value)
}

/// Read a float as `strtod` does, but a hexadecimal one needs an exponent.
pub(crate) fn float_of(text: &str, base_type: BaseType) -> Result<f64, String> {
    let digits = text.trim_start_matches(SPACE);
    let magnitude = digits.strip_prefix(['+', '-']).unwrap_or(digits);
    let is_hex = magnitude.starts_with("0x") || magnitude.starts_with("0X");
    if is_hex && !magnitude.contains(['p', 'P']) {
        return Err(format!(
            "invalid number, the exponent suffix of hexadecimal floating-point literals is \
             mandatory: \"{text}\""
        ));
    }
    let value = if magnitude.starts_with(['+', '-']) {
        None
    } else if is_hex {
        hexadecimal(digits, &magnitude[2..])
    } else if base_type == BaseType::BASE_TYPE_FLOAT {
        // Not by way of a double, which would round twice.
        digits.parse::<f32>().ok().map(f64::from)
    } else {
        digits.parse().ok()
    };
    value.ok_or_else(|| format!("invalid number: \"{text}\""))
}

/// Read `text`, which is `digits` with a sign and prefix.
fn hexadecimal(text: &str, digits: &str) -> Option<f64> {
    let (mantissa, exponent) = digits.split_once(['p', 'P'])?;
    let power = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    let has_digit = mantissa.bytes().any(|byte| byte.is_ascii_hexdigit());
    let is_mantissa = |byte: u8| byte.is_ascii_hexdigit() || byte == b'.';
    if !has_digit || !mantissa.bytes().all(is_mantissa) || power.is_empty() {
        return None;
    }
    float_constant(text)
}

/// The smallest and the largest value of an integer type. A bool is a byte.
pub(crate) fn limits(base_type: BaseType) -> (i128, i128) {
    match base_type {
        BaseType::BASE_TYPE_BYTE => (i8::MIN.into(), i8::MAX.into()),
        BaseType::BASE_TYPE_SHORT => (i16::MIN.into(), i16::MAX.into()),
        BaseType::BASE_TYPE_U_SHORT => (0, u16::MAX.into()),
        BaseType::BASE_TYPE_INT => (i32::MIN.into(), i32::MAX.into()),
        BaseType::BASE_TYPE_U_INT => (0, u32::MAX.into()),
        BaseType::BASE_TYPE_LONG => (i64::MIN.into(), i64::MAX.into()),
        BaseType::BASE_TYPE_U_LONG => (0, u64::MAX.into()),
        _ => (0, u8::MAX.into()),
    }
}

/// The name of a type in a schema.
pub(crate) fn type_name(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::BASE_TYPE_BOOL => "bool",
        BaseType::BASE_TYPE_BYTE => "byte",
        BaseType::BASE_TYPE_U_BYTE => "ubyte",
        BaseType::BASE_TYPE_SHORT => "short",
        BaseType::BASE_TYPE_U_SHORT => "ushort",
        BaseType::BASE_TYPE_INT => "int",
        BaseType::BASE_TYPE_U_INT => "uint",
        BaseType::BASE_TYPE_LONG => "long",
        BaseType::BASE_TYPE_U_LONG => "ulong",
        BaseType::BASE_TYPE_FLOAT => "float",
        BaseType::BASE_TYPE_DOUBLE => "double",
        BaseType::BASE_TYPE_STRING => "string",
        _ => "",
    }
}

/// The result of a conversion function such as `rad(180)`, with the 12 digits
/// that upstream keeps. `None` if there is no such function.
pub(crate) fn call(function: &str, x: f64) -> Option<String> {
    let result = match function {
        "deg" => x / std::f64::consts::PI * 180.0,
        "rad" => x * std::f64::consts::PI / 180.0,
        "sin" => x.sin(),
        "cos" => x.cos(),
        "tan" => x.tan(),
        "asin" => x.asin(),
        "acos" => x.acos(),
        "atan" => x.atan(),
        _ => return None,
    };
    let text = format!("{result:.12}");
    let Some((whole, fraction)) = text.split_once('.') else {
        return Some(text.to_ascii_lowercase());
    };
    // At least one digit stays.
    let kept = fraction.trim_end_matches('0');
    Some(format!(
        "{whole}.{}",
        if kept.is_empty() { "0" } else { kept }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_have_to_fit_their_type() {
        // Arrange
        let cases = [
            ("255", BaseType::BASE_TYPE_U_BYTE, Some(255)),
            ("256", BaseType::BASE_TYPE_U_BYTE, None),
            ("0x10", BaseType::BASE_TYPE_INT, Some(16)),
            ("-0xFF", BaseType::BASE_TYPE_SHORT, Some(-255)),
            ("+007", BaseType::BASE_TYPE_BYTE, Some(7)),
            ("-1", BaseType::BASE_TYPE_U_LONG, None),
            ("18446744073709551616", BaseType::BASE_TYPE_U_LONG, None),
            ("1.0", BaseType::BASE_TYPE_INT, None),
            ("", BaseType::BASE_TYPE_INT, None),
        ];

        for (text, base_type, expected) in cases {
            // Act
            let value = integer_of(text, base_type);

            // Assert
            assert_eq!(value.ok(), expected, "{text}");
        }
    }

    #[test]
    fn a_hexadecimal_float_needs_digits_and_an_exponent() {
        // Arrange
        let cases = [
            ("0x1.8p3", Some(12.0)),
            ("-0x.8p0", Some(-0.5)),
            ("0X1", None),
            ("0x.p1", None),
            ("0x1p", None),
            ("1.5", Some(1.5)),
            ("+-1", None),
        ];

        for (text, expected) in cases {
            // Act
            let value = float_of(text, BaseType::BASE_TYPE_DOUBLE);

            // Assert
            assert_eq!(value.ok(), expected, "{text}");
        }
    }

    #[test]
    fn functions_keep_twelve_digits() {
        // Act
        let results = [call("rad", 180.0), call("cos", 0.0), call("log", 1.0)];

        // Assert
        let expected = [Some("3.14159265359"), Some("1.0"), None];
        assert_eq!(results, expected.map(|text| text.map(str::to_string)));
    }
}
