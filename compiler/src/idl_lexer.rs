//! The lexer of upstream's `idl_parser.cpp` (`Parser::Next`, Apache-2.0). It
//! reads schemas, `.proto` files and JSON.

use std::borrow::Cow;

/// What the lexer has read last. Its text is in [`Lexer::text`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Token {
    Eof,
    /// A string in quotes; the text is without them, with escapes resolved.
    String,
    Integer,
    Float,
    Identifier,
    /// A single character, such as `{`, or the sign in front of `-nan`.
    Symbol(u8),
}

#[derive(Clone)]
pub(crate) struct Lexer<'a> {
    source: &'a [u8],
    cursor: usize,
    pub line: usize,
    /// Where the current line starts in the source.
    line_start: usize,
    /// Where the token starts in the source.
    pub start: usize,
    allow_non_utf8: bool,
    pub token: Token,
    /// The text of a string, number or identifier.
    pub text: Vec<u8>,
    /// The `///` comments in front of the token, without the slashes.
    pub doc_comment: Vec<Vec<u8>>,
    /// The line and column of the first of them.
    pub doc_position: Option<(usize, usize)>,
    /// Whether [`Self::next`] returned a lexing error.
    pub failed: bool,
}

/// What is wrong, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct LexError {
    pub line: usize,
    pub column: usize,
    pub message: String,
}

impl From<LexError> for String {
    fn from(error: LexError) -> Self {
        format!("line {}: {}", error.line, error.message)
    }
}

type LexResult = Result<(), LexError>;

impl<'a> Lexer<'a> {
    /// Start at the first token of `source`.
    pub fn new(source: &'a [u8], allow_non_utf8: bool) -> Result<Self, LexError> {
        // Upstream reads C strings, which end at a zero byte.
        let end = source.iter().position(|&byte| byte == 0);
        let mut lexer = Self {
            source: &source[..end.unwrap_or(source.len())],
            cursor: 0,
            line: 1,
            line_start: 0,
            start: 0,
            allow_non_utf8,
            token: Token::Eof,
            text: Vec::new(),
            doc_comment: Vec::new(),
            doc_position: None,
            failed: false,
        };
        if lexer.source.starts_with(b"\xEF\xBB\xBF") {
            lexer.cursor = 3;
        } else if lexer.peek(0) == 0xEF {
            return Err(lexer.fail("invalid utf-8 byte order mark"));
        }
        lexer.next()?;
        if lexer.token == Token::Eof {
            return Err(lexer.fail("input file is empty"));
        }
        Ok(lexer)
    }

    /// `message` with the current line.
    pub fn error(&self, message: impl std::fmt::Display) -> String {
        self.fail(message).into()
    }

    /// An error at the current token.
    pub fn fail(&self, message: impl std::fmt::Display) -> LexError {
        LexError {
            line: self.line,
            column: self.column(),
            message: message.to_string(),
        }
    }

    /// The column of the token, from 1. It counts bytes.
    pub fn column(&self) -> usize {
        self.start.saturating_sub(self.line_start) + 1
    }

    pub fn is(&self, symbol: u8) -> bool {
        self.token == Token::Symbol(symbol)
    }

    pub fn is_identifier(&self, name: &str) -> bool {
        self.token == Token::Identifier && self.text == name.as_bytes()
    }

    /// The text of the token, which is UTF-8 unless that is not checked.
    pub fn text(&self) -> String {
        self.borrowed_text().into_owned()
    }

    pub fn borrowed_text(&self) -> Cow<'_, str> {
        String::from_utf8_lossy(&self.text)
    }

    /// How messages name the current token.
    pub fn describe(&self) -> String {
        match self.token {
            Token::Eof => "end of file".to_string(),
            Token::String => "string constant".to_string(),
            Token::Integer => "integer constant".to_string(),
            Token::Float => "float constant".to_string(),
            Token::Identifier => self.text(),
            Token::Symbol(symbol) => char::from(symbol).to_string(),
        }
    }

    /// Skip `token`, or fail if something else is next.
    pub fn expect(&mut self, token: Token) -> LexResult {
        if self.token != token {
            let expected = match token {
                Token::Identifier => "identifier".to_string(),
                Token::Symbol(symbol) => char::from(symbol).to_string(),
                Token::String => "string constant".to_string(),
                Token::Integer => "integer constant".to_string(),
                Token::Float => "float constant".to_string(),
                Token::Eof => "end of file".to_string(),
            };
            let message = format!("expecting: {expected} instead got: {}", self.describe());
            return Err(self.fail(message));
        }
        self.next()
    }

    pub fn expect_symbol(&mut self, symbol: u8) -> LexResult {
        self.expect(Token::Symbol(symbol))
    }

    /// Where the token ends in the source.
    pub fn end(&self) -> usize {
        self.cursor
    }

    /// Whether the token is directly followed by `(`, like a function name.
    pub fn is_call(&self) -> bool {
        self.peek(0) == b'('
    }

    /// Whether the string that was read last is ASCII without any escapes.
    pub fn is_plain_string(&self) -> bool {
        let quoted = self.source.get(self.start + 1..self.cursor - 1);
        quoted == Some(&self.text) && self.text.iter().all(|byte| (b' '..=b'~').contains(byte))
    }

    /// The byte `offset` after the cursor, or 0 after the end.
    fn peek(&self, offset: usize) -> u8 {
        let byte = self.source.get(self.cursor + offset);
        byte.copied().unwrap_or(0)
    }

    fn rest(&self) -> &[u8] {
        self.source.get(self.cursor..).unwrap_or_default()
    }

    fn skip_while(&mut self, accept: impl Fn(u8) -> bool) {
        while self.cursor < self.source.len() && accept(self.peek(0)) {
            self.cursor += 1;
        }
    }

    fn new_line(&mut self, start: usize) {
        self.line += 1;
        self.line_start = start;
    }

    /// Read the next token.
    pub fn next(&mut self) -> LexResult {
        let result = self.next_token();
        if result.is_err() {
            self.failed = true;
        }
        result
    }

    fn next_token(&mut self) -> LexResult {
        self.doc_comment.clear();
        self.doc_position = None;
        self.text.clear();
        let mut seen_newline = self.cursor == 0;
        loop {
            let byte = self.peek(0);
            if self.cursor >= self.source.len() {
                self.start = self.cursor;
                self.token = Token::Eof;
                return Ok(());
            }
            self.start = self.cursor;
            self.cursor += 1;
            match byte {
                b' ' | b'\r' | b'\t' => {}
                b'\n' => {
                    self.new_line(self.cursor);
                    seen_newline = true;
                }
                b'{' | b'}' | b'(' | b')' | b'[' | b']' | b'<' | b'>' | b',' | b':' | b';'
                | b'=' => {
                    self.token = Token::Symbol(byte);
                    return Ok(());
                }
                b'"' | b'\'' => return self.string(byte),
                b'/' if self.peek(0) == b'/' => {
                    self.cursor += 1;
                    let start = self.cursor;
                    self.skip_while(|byte| byte != b'\n' && byte != b'\r');
                    if self.source.get(start) == Some(&b'/') {
                        if !seen_newline {
                            return Err(
                                self.fail("a documentation comment should be on a line on its own")
                            );
                        }
                        let comment = self.source[start + 1..self.cursor].to_vec();
                        self.doc_comment.push(comment);
                        self.doc_position.get_or_insert((self.line, self.column()));
                    }
                }
                b'/' if self.peek(0) == b'*' => {
                    self.cursor += 1;
                    while !self.rest().starts_with(b"*/") {
                        if self.cursor >= self.source.len() {
                            return Err(self.fail("end of file in comment"));
                        }
                        if self.peek(0) == b'\n' {
                            self.new_line(self.cursor + 1);
                        }
                        self.cursor += 1;
                    }
                    self.cursor += 2;
                }
                _ if is_identifier_start(byte) => {
                    let start = self.cursor - 1;
                    self.skip_while(is_identifier_byte);
                    self.text.extend(&self.source[start..self.cursor]);
                    self.token = Token::Identifier;
                    return Ok(());
                }
                _ => return self.sign_or_number(byte),
            }
        }
    }

    fn sign_or_number(&mut self, first: u8) -> LexResult {
        let start = self.cursor - 1;
        let has_sign = matches!(first, b'+' | b'-');
        if has_sign {
            if self.rest().starts_with(b"inf") && !is_identifier_byte(self.peek(3)) {
                self.cursor += 3;
                self.text.extend(&self.source[start..self.cursor]);
                self.token = Token::Float;
                return Ok(());
            }
            // Such as `-nan`. The caller joins the two tokens.
            if is_identifier_start(self.peek(0)) {
                self.token = Token::Symbol(first);
                return Ok(());
            }
        }
        if first == b'.' && !self.peek(0).is_ascii_digit() {
            self.token = Token::Symbol(first);
            return Ok(());
        }
        if !(first.is_ascii_digit() || has_sign || first == b'.') {
            let name = match first {
                b' '..=b'~' => char::from(first).to_string(),
                _ => format!("code: {}", first as i8),
            };
            return Err(self.fail(format!("illegal character: {name}")));
        }
        self.number(start, first)
    }

    fn number(&mut self, start: usize, first: u8) -> LexResult {
        // The number of points that may still follow.
        let mut points = if first == b'.' { 0 } else { 1 };
        let mut leading = first;
        let mut digits_from = self.cursor - usize::from(first.is_ascii_digit());
        if !first.is_ascii_digit() && self.peek(0).is_ascii_digit() {
            digits_from = self.cursor;
            leading = self.peek(0);
            self.cursor += 1;
        }
        let is_hex = points == 1 && leading == b'0' && matches!(self.peek(0), b'x' | b'X');
        if is_hex {
            self.cursor += 1;
            digits_from = self.cursor;
        }
        loop {
            if is_hex {
                self.skip_while(|byte| byte.is_ascii_hexdigit());
            } else {
                self.skip_while(|byte| byte.is_ascii_digit());
            }
            if self.peek(0) != b'.' {
                break;
            }
            self.cursor += 1;
            points -= 1;
            if points < 0 {
                break;
            }
        }
        if points >= 0 && self.cursor > digits_from {
            // A hexadecimal float needs an exponent.
            if is_hex && points == 0 {
                digits_from = self.cursor;
            }
            let has_exponent = match self.peek(0) {
                b'p' | b'P' => is_hex,
                b'e' | b'E' => true,
                _ => false,
            };
            if has_exponent {
                points = 0;
                self.cursor += 1;
                if matches!(self.peek(0), b'+' | b'-') {
                    self.cursor += 1;
                }
                digits_from = self.cursor;
                self.skip_while(|byte| byte.is_ascii_digit());
                if self.peek(0) == b'.' {
                    self.cursor += 1;
                    points = -1;
                }
            }
        }
        let text = &self.source[start..self.cursor];
        if points < 0 || self.cursor <= digits_from {
            let message = format!("invalid number: {}", String::from_utf8_lossy(text));
            return Err(self.fail(message));
        }
        self.text.extend(text);
        self.token = if points == 0 {
            Token::Float
        } else {
            Token::Integer
        };
        Ok(())
    }

    fn string(&mut self, quote: u8) -> LexResult {
        let mut high_surrogate: Option<u32> = None;
        let mut is_plain_ascii = true;
        loop {
            let byte = self.peek(0);
            if byte == quote {
                break;
            }
            // Also the end of the input.
            if byte < b' ' {
                return Err(self.fail("illegal character in string constant"));
            }
            self.cursor += 1;
            let is_unicode = byte == b'\\' && self.peek(0) == b'u';
            if high_surrogate.is_some() && !is_unicode {
                return Err(self.fail("illegal Unicode sequence (unpaired high surrogate)"));
            }
            if byte != b'\\' {
                is_plain_ascii &= byte <= b'~';
                self.text.push(byte);
                continue;
            }
            is_plain_ascii = false;
            let escape = self.peek(0);
            self.cursor += 1;
            match escape {
                b'n' => self.text.push(b'\n'),
                b't' => self.text.push(b'\t'),
                b'r' => self.text.push(b'\r'),
                b'b' => self.text.push(0x08),
                b'f' => self.text.push(0x0C),
                b'"' | b'\'' | b'\\' | b'/' => self.text.push(escape),
                b'x' => {
                    // Not in the JSON standard.
                    let [byte, ..] = self.hex_digits(2)?.to_le_bytes();
                    self.text.push(byte);
                }
                b'u' => self.unicode_escape(&mut high_surrogate)?,
                _ => return Err(self.fail("unknown escape code in string constant")),
            }
        }
        if high_surrogate.is_some() {
            return Err(self.fail("illegal Unicode sequence (unpaired high surrogate)"));
        }
        self.cursor += 1;
        if !is_plain_ascii && !self.allow_non_utf8 && std::str::from_utf8(&self.text).is_err() {
            return Err(self.fail("illegal UTF-8 sequence"));
        }
        self.token = Token::String;
        Ok(())
    }

    fn unicode_escape(&mut self, high_surrogate: &mut Option<u32>) -> LexResult {
        let value = self.hex_digits(4)?;
        let code_point = match (value, high_surrogate.take()) {
            (0xD800..=0xDBFF, None) => {
                *high_surrogate = Some(value);
                return Ok(());
            }
            (0xD800..=0xDBFF, Some(_)) => {
                return Err(self.fail("illegal Unicode sequence (multiple high surrogates)"));
            }
            (0xDC00..=0xDFFF, Some(high)) => 0x10000 + ((high & 0x3FF) << 10) + (value & 0x3FF),
            (0xDC00..=0xDFFF, None) => {
                return Err(self.fail("illegal Unicode sequence (unpaired low surrogate)"));
            }
            (_, Some(_)) => {
                return Err(self.fail("illegal Unicode sequence (unpaired high surrogate)"));
            }
            (_, None) => value,
        };
        let character = char::from_u32(code_point)
            .ok_or_else(|| self.fail("illegal Unicode sequence (not a character)"))?;
        self.text
            .extend(character.encode_utf8(&mut [0; 4]).as_bytes());
        Ok(())
    }

    fn hex_digits(&mut self, count: usize) -> Result<u32, LexError> {
        let digits = self.rest().get(..count).unwrap_or_default();
        let value = std::str::from_utf8(digits)
            .ok()
            .filter(|digits| !digits.is_empty())
            .filter(|digits| digits.bytes().all(|digit| digit.is_ascii_hexdigit()))
            .and_then(|digits| u32::from_str_radix(digits, 16).ok());
        self.cursor += count;
        value.ok_or_else(|| {
            self.fail(format!(
                "escape code must be followed by {count} hex digits"
            ))
        })
    }
}

fn is_identifier_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_'
}

fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The value of a float constant, including `-infinity` and `0x1.8p3`.
pub(crate) fn float_constant(text: &str) -> Option<f64> {
    let (is_negative, magnitude) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let hex = magnitude
        .strip_prefix("0x")
        .or_else(|| magnitude.strip_prefix("0X"));
    let value = match hex {
        Some(hex) => hexadecimal_float(hex)?,
        None => magnitude.parse().ok()?,
    };
    Some(match (value.is_nan(), is_negative) {
        // Upstream has no negative NaN.
        (true, _) => f64::NAN,
        (false, true) => -value,
        (false, false) => value,
    })
}

fn hexadecimal_float(text: &str) -> Option<f64> {
    let (mantissa, exponent) = text.split_once(['p', 'P']).unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let mut value = 0_u64;
    // The power of two of the last digit in `value`.
    let mut scale = -4 * i64::try_from(fraction.len()).ok()?;
    for digit in whole.chars().chain(fraction.chars()) {
        let digit = u64::from(digit.to_digit(16)?);
        if value >> 60 == 0 {
            value = value << 4 | digit;
        } else {
            // Too small to matter, except for the direction of rounding.
            value |= u64::from(digit != 0);
            scale += 4;
        }
    }
    let exponent: i64 = exponent.parse().ok()?;
    let scale = scale.saturating_add(exponent).clamp(-2200, 2200) as i32;
    // In steps, since 2^scale alone may be out of range.
    let steps = [scale / 3, scale / 3, scale - scale / 3 * 2];
    Some(
        steps
            .into_iter()
            .fold(value as f64, |value, step| value * 2_f64.powi(step)),
    )
}

/// Upstream's `EscapeString`: `bytes` in quotes, with escapes. Characters that
/// are not ASCII are written as `\uXXXX` unless `natural_utf8` is set, and bytes
/// that are not UTF-8 as `\xNN`. `None` if there are such bytes without
/// `allow_non_utf8`.
///
/// Like upstream, `natural_utf8` leaves control characters unescaped as well,
/// although JSON does not allow these in a string.
pub fn escape_string(bytes: &[u8], allow_non_utf8: bool, natural_utf8: bool) -> Option<String> {
    let mut output = String::with_capacity(bytes.len() + 2);
    output.push('"');
    for chunk in bytes.utf8_chunks() {
        let is_plain = |byte: &u8| matches!(byte, b' '..=b'~') && !matches!(byte, b'"' | b'\\');
        let plain = chunk.valid().bytes().take_while(|byte| is_plain(byte));
        let (plain, rest) = chunk.valid().split_at(plain.count());
        output.push_str(plain);
        for character in rest.chars() {
            match character {
                '\n' => output.push_str("\\n"),
                '\t' => output.push_str("\\t"),
                '\r' => output.push_str("\\r"),
                '\u{8}' => output.push_str("\\b"),
                '\u{C}' => output.push_str("\\f"),
                '"' | '\\' => output.extend(['\\', character]),
                ' '..='~' => output.push(character),
                _ if natural_utf8 => output.push(character),
                _ => {
                    for unit in character.encode_utf16(&mut [0; 2]) {
                        output.push_str(&format!("\\u{unit:04X}"));
                    }
                }
            }
        }
        if !allow_non_utf8 && !chunk.invalid().is_empty() {
            return None;
        }
        for byte in chunk.invalid() {
            output.push_str(&format!("\\x{byte:02X}"));
        }
    }
    output.push('"');
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::{escape_string, float_constant, Lexer, Token};

    fn tokens(source: &str) -> Result<Vec<(Token, String)>, String> {
        let mut lexer = Lexer::new(source.as_bytes(), false)?;
        let mut found = Vec::new();
        while lexer.token != Token::Eof {
            found.push((lexer.token, lexer.text()));
            lexer.next()?;
        }
        Ok(found)
    }

    #[test]
    fn numbers_are_split_from_signs_and_names() {
        // Arrange
        let source = "1 -2.5 0x1F +inf -nan .5 1e3 a.b";

        // Act
        let found = tokens(source).unwrap();

        // Assert
        let expected = [
            (Token::Integer, "1"),
            (Token::Float, "-2.5"),
            (Token::Integer, "0x1F"),
            (Token::Float, "+inf"),
            (Token::Symbol(b'-'), ""),
            (Token::Identifier, "nan"),
            (Token::Float, ".5"),
            (Token::Float, "1e3"),
            (Token::Identifier, "a"),
            (Token::Symbol(b'.'), ""),
            (Token::Identifier, "b"),
        ];
        assert_eq!(found, expected.map(|(token, text)| (token, text.into())));
    }

    #[test]
    fn malformed_tokens_are_errors() {
        // Arrange
        let sources = [
            "1.2.3",
            "0x1.8",
            "1e",
            "-",
            "'open",
            "'\\q'",
            "'\\x1'",
            "'\\uD800'",
            "'\\xFF'",
            "/* open",
            "#",
            "a /// b",
            "",
        ];

        for source in sources {
            // Act
            let found = tokens(source);

            // Assert
            assert!(found.is_err(), "{source}: {found:?}");
        }
    }

    #[test]
    fn hexadecimal_floats_have_a_binary_exponent() {
        // Arrange
        let text = "-0x1.8p3";

        // Act
        let value = float_constant(text);

        // Assert
        assert_eq!(value, Some(-12.0));
    }

    #[test]
    fn strings_are_escaped_as_asked() {
        // Arrange
        let text = "a\"\\\n\u{1}\u{7F}\u{20AC}\u{1F60E}".as_bytes();
        let damaged = b"\xC3\xA9\xFF";

        // Act
        let escaped = escape_string(text, false, false);
        let natural = escape_string(text, false, true);
        let bytes = escape_string(damaged, true, false);
        let refused = escape_string(damaged, false, false);

        // Assert
        let ascii = r#""a\"\\\n\u0001\u007F\u20AC\uD83D\uDE0E""#;
        assert_eq!(escaped.as_deref(), Some(ascii));
        let expected = "\"a\\\"\\\\\\n\u{1}\u{7F}\u{20AC}\u{1F60E}\"";
        assert_eq!(natural.as_deref(), Some(expected));
        assert_eq!(bytes.as_deref(), Some(r#""\u00E9\xFF""#));
        assert_eq!(refused, None);
    }
}
