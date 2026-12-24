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
    let mut lexer = Lexer::new(source, allow_non_utf8).map_err(FlexBufferError::Json)?;
    parse_value(&mut lexer, strict)
}

/// Convert the value that starts at the current token of `lexer`, and leave the
/// lexer after it.
pub(crate) fn parse_value(lexer: &mut Lexer, strict: bool) -> Result<Vec<u8>, FlexBufferError> {
    let mut parser = Parser {
        lexer,
        strict,
        builder: Builder::new(),
    };
    parser.value(1)?;
    parser.builder.finish()
}

struct Parser<'l, 's> {
    lexer: &'l mut Lexer<'s>,
    strict: bool,
    builder: Builder,
}

impl Parser<'_, '_> {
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
                self.builder.int(self.lexer.text().parse().unwrap_or(0));
                self.next()
            }
            Token::Float => self.float(self.lexer.text()),
            Token::Symbol(sign @ (b'+' | b'-')) => {
                self.next()?;
                let name = format!("{}{}", char::from(sign), self.lexer.text());
                self.float(name)
            }
            Token::Identifier => match self.lexer.text().as_str() {
                "true" => self.word(|builder| builder.bool(true)),
                "false" => self.word(|builder| builder.bool(false)),
                "null" => self.word(Builder::null),
                name @ ("nan" | "inf" | "infinity") => self.float(name.to_string()),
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
        self.lexer.next().map_err(FlexBufferError::Json)
    }

    fn word(&mut self, add: impl FnOnce(&mut Builder)) -> Result<(), FlexBufferError> {
        add(&mut self.builder);
        self.next()
    }

    fn float(&mut self, text: String) -> Result<(), FlexBufferError> {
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
        self.lexer.expect(token).map_err(FlexBufferError::Json)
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
