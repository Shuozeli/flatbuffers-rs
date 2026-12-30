//! Reads JSON into a FlexBuffer. A port of `ParseFlexBufferValue` of upstream's
//! `idl_parser.cpp` (Apache-2.0).

use super::{Builder, FlexBufferError, MAX_DEPTH};
use crate::idl_lexer::{float_constant, Lexer, Token};

/// Convert JSON text to a FlexBuffer, like `flatc --flexbuffers --binary`.
///
/// Unless `strict` is set, keys need no quotes and a trailing comma is fine.
/// `allow_non_utf8` accepts strings that are not UTF-8. Like upstream, ignore
/// what follows the first value.
pub fn json_to_flexbuffer(
    source: &[u8],
    strict: bool,
    allow_non_utf8: bool,
) -> Result<Vec<u8>, FlexBufferError> {
    let mut lexer =
        Lexer::new(source, allow_non_utf8).map_err(|error| FlexBufferError::Json(error.into()))?;
    parse_value(&mut lexer, strict)
}

/// Convert the value that starts at the current token of `lexer`, and leave the
/// lexer after it.
pub(crate) fn parse_value(lexer: &mut Lexer, strict: bool) -> Result<Vec<u8>, FlexBufferError> {
    let mut builder = Builder::new();
    let mut parser = Parser {
        lexer,
        strict,
        builder: &mut builder,
    };
    parser.value(1)?;
    builder.finish()
}

/// Like [`json_to_flexbuffer`], with a builder of the caller. What it got before
/// an error stays there.
pub fn read_json(
    source: &[u8],
    strict: bool,
    allow_non_utf8: bool,
    builder: &mut impl JsonBuilder,
) -> Result<(), FlexBufferError> {
    let mut lexer =
        Lexer::new(source, allow_non_utf8).map_err(|error| FlexBufferError::Json(error.into()))?;
    let mut parser = Parser {
        lexer: &mut lexer,
        strict,
        builder,
    };
    parser.value(1)
}

/// Takes the values of a JSON text in order. The methods do the same as those of
/// [`Builder`].
pub trait JsonBuilder {
    fn null(&mut self);
    fn bool(&mut self, value: bool);
    fn int(&mut self, value: i64);
    fn double(&mut self, value: f64);
    fn string(&mut self, text: &[u8]);
    fn key(&mut self, key: &[u8]);
    fn start(&self) -> usize;
    fn end_vector(&mut self, start: usize) -> Result<(), FlexBufferError>;
    fn end_map(&mut self, start: usize) -> Result<(), FlexBufferError>;
}

impl JsonBuilder for Builder {
    fn null(&mut self) {
        self.null();
    }

    fn bool(&mut self, value: bool) {
        self.bool(value);
    }

    fn int(&mut self, value: i64) {
        self.int(value);
    }

    fn double(&mut self, value: f64) {
        self.double(value);
    }

    fn string(&mut self, text: &[u8]) {
        self.string(text);
    }

    fn key(&mut self, key: &[u8]) {
        self.key(key);
    }

    fn start(&self) -> usize {
        self.start()
    }

    fn end_vector(&mut self, start: usize) -> Result<(), FlexBufferError> {
        self.end_vector(start)
    }

    fn end_map(&mut self, start: usize) -> Result<(), FlexBufferError> {
        self.end_map(start)
    }
}

struct Parser<'l, 's, B> {
    lexer: &'l mut Lexer<'s>,
    strict: bool,
    builder: &'l mut B,
}

impl<B: JsonBuilder> Parser<'_, '_, B> {
    fn value(&mut self, depth: usize) -> Result<(), FlexBufferError> {
        if depth > MAX_DEPTH {
            return self.error(format!("maximum parsing depth {depth} reached"));
        }
        match self.lexer.token {
            Token::Symbol(b'{') => {
                let start = self.builder.start();
                self.list(b'}', depth, Self::map_entry)?;
                self.builder.end_map(start)
            }
            Token::Symbol(b'[') => {
                let start = self.builder.start();
                self.list(b']', depth, Self::value)?;
                self.builder.end_vector(start)
            }
            Token::String => {
                self.builder.string(&self.lexer.text);
                self.next()
            }
            Token::Integer => {
                // Upstream writes 0 for a number that is hexadecimal or does
                // not fit, too.
                let value = self.lexer.borrowed_text().parse().unwrap_or(0);
                self.builder.int(value);
                self.next()
            }
            Token::Float => self.float(""),
            Token::Symbol(sign @ (b'+' | b'-')) => {
                self.next()?;
                self.float(if sign == b'-' { "-" } else { "+" })
            }
            Token::Identifier => match self.lexer.text.as_slice() {
                b"true" => self.word(|builder| builder.bool(true)),
                b"false" => self.word(|builder| builder.bool(false)),
                b"null" => self.word(B::null),
                b"nan" | b"inf" | b"infinity" => self.float(""),
                _ => self.unexpected_value(),
            },
            _ => self.unexpected_value(),
        }
    }

    fn unexpected_value(&self) -> Result<(), FlexBufferError> {
        self.error(format!(
            "cannot parse value starting with: {}",
            self.lexer.describe()
        ))
    }

    fn error(&self, message: String) -> Result<(), FlexBufferError> {
        Err(FlexBufferError::Json(self.lexer.error(message)))
    }

    fn next(&mut self) -> Result<(), FlexBufferError> {
        self.lexer
            .next()
            .map_err(|error| FlexBufferError::Json(error.into()))
    }

    fn word(&mut self, add: impl FnOnce(&mut B)) -> Result<(), FlexBufferError> {
        add(self.builder);
        self.next()
    }

    /// The token is a float, or what follows the token `sign`.
    fn float(&mut self, sign: &str) -> Result<(), FlexBufferError> {
        let mut text = self.lexer.borrowed_text();
        if !sign.is_empty() {
            text.to_mut().insert_str(0, sign);
        }
        let Some(value) = float_constant(&text) else {
            return self.error(format!("unexpected floating-point constant: {text}"));
        };
        self.builder.double(value);
        self.next()
    }

    fn map_entry(&mut self, depth: usize) -> Result<(), FlexBufferError> {
        let is_bare = self.lexer.token == Token::Identifier && !self.strict;
        self.builder.key(&self.lexer.text);
        let expected = if is_bare {
            Token::Identifier
        } else {
            Token::String
        };
        self.expect(expected)?;
        self.expect(Token::Symbol(b':'))?;
        self.value(depth)
    }

    fn expect(&mut self, token: Token) -> Result<(), FlexBufferError> {
        self.lexer
            .expect(token)
            .map_err(|error| FlexBufferError::Json(error.into()))
    }

    /// Read elements that are separated by commas, from the opening symbol up
    /// to `end`.
    fn list(
        &mut self,
        end: u8,
        depth: usize,
        element: impl Fn(&mut Self, usize) -> Result<(), FlexBufferError>,
    ) -> Result<(), FlexBufferError> {
        self.next()?;
        let mut is_first = true;
        loop {
            if self.lexer.is(end) && (is_first || !self.strict) {
                return self.next();
            }
            is_first = false;
            element(self, depth + 1)?;
            if self.lexer.is(end) {
                return self.next();
            }
            self.expect(Token::Symbol(b','))?;
        }
    }
}
