use crate::error::{ParseError, Result};

/// Token kind produced by the FBS tokenizer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    /// Identifier (includes keywords like `table`, `enum`, `true`, `false`, `nan`, `inf`, etc.)
    Ident,
    /// Integer literal (decimal or hex, no sign).
    IntLit,
    /// Float literal (no sign, no inf/nan -- those are Ident).
    FloatLit,
    /// String literal (quotes stripped, escape sequences preserved as-is).
    StringLit,
    /// Doc comment line (`///` prefix stripped).
    DocComment,

    // Symbols
    LBrace,    // {
    RBrace,    // }
    LParen,    // (
    RParen,    // )
    LBracket,  // [
    RBracket,  // ]
    Colon,     // :
    Semicolon, // ;
    Comma,     // ,
    Eq,        // =
    Dot,       // .
    Plus,      // +
    Minus,     // -

    Eof,
}

impl std::fmt::Display for TokenKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Ident => "identifier",
            Self::IntLit => "integer constant",
            Self::FloatLit => "float constant",
            Self::StringLit => "string constant",
            Self::DocComment => "documentation comment",
            Self::LBrace => "{",
            Self::RBrace => "}",
            Self::LParen => "(",
            Self::RParen => ")",
            Self::LBracket => "[",
            Self::RBracket => "]",
            Self::Colon => ":",
            Self::Semicolon => ";",
            Self::Comma => ",",
            Self::Eq => "=",
            Self::Dot => ".",
            Self::Plus => "+",
            Self::Minus => "-",
            Self::Eof => "end of file",
        })
    }
}

/// A token with its text and source location.
#[derive(Debug, Clone)]
pub struct Token {
    pub kind: TokenKind,
    /// The raw text content of the token.
    /// For StringLit: content between quotes (escape sequences preserved).
    /// For DocComment: text after `///` prefix.
    /// For Ident: the identifier text.
    /// For IntLit/FloatLit: the numeric text.
    /// For symbols: the symbol character.
    /// For Eof: empty string.
    pub text: String,
    /// 1-based line number.
    pub line: u32,
    /// 1-based column number.
    pub col: u32,
}

/// Tokenize FBS source into a vector of tokens.
pub fn tokenize(source: &str) -> Result<Vec<Token>> {
    let mut tokenizer = Tokenizer::new(source);
    tokenizer.tokenize()
}

struct Tokenizer<'src> {
    source: &'src [u8],
    pos: usize,
    line: u32,
    col: u32,
}

impl<'src> Tokenizer<'src> {
    fn new(source: &'src str) -> Self {
        Self {
            source: source.as_bytes(),
            pos: 0,
            line: 1,
            col: 1,
        }
    }

    fn tokenize(&mut self) -> Result<Vec<Token>> {
        let mut tokens = Vec::new();
        loop {
            self.skip_whitespace_and_comments();
            if self.pos >= self.source.len() {
                tokens.push(Token {
                    kind: TokenKind::Eof,
                    text: String::new(),
                    line: self.line,
                    col: self.col,
                });
                break;
            }
            tokens.push(self.next_token()?);
        }
        Ok(tokens)
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.source.get(self.pos + offset).copied()
    }

    fn advance(&mut self) -> u8 {
        let ch = self.source[self.pos];
        self.pos += 1;
        if ch == b'\n' {
            self.line += 1;
            self.col = 1;
        } else {
            self.col += 1;
        }
        ch
    }

    /// Go to the end of the line, which can also be a lone carriage return.
    fn skip_line(&mut self) {
        while self.pos < self.source.len() && !matches!(self.source[self.pos], b'\n' | b'\r') {
            self.advance();
        }
    }

    fn skip_whitespace_and_comments(&mut self) {
        loop {
            // Skip whitespace
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_whitespace() {
                self.advance();
            }

            if self.pos >= self.source.len() {
                break;
            }

            // Check for comments
            if self.source[self.pos] == b'/' {
                if self.peek_at(1) == Some(b'/') {
                    // Check for doc comment (///) vs regular comment (//)
                    if self.peek_at(2) == Some(b'/') {
                        // Doc comment -- don't skip, let next_token handle it
                        break;
                    }
                    self.skip_line();
                    continue;
                } else if self.peek_at(1) == Some(b'*') {
                    // Block comment -- skip to */
                    self.advance(); // /
                    self.advance(); // *
                    loop {
                        if self.pos >= self.source.len() {
                            break;
                        }
                        if self.source[self.pos] == b'*' && self.peek_at(1) == Some(b'/') {
                            self.advance(); // *
                            self.advance(); // /
                            break;
                        }
                        self.advance();
                    }
                    continue;
                }
            }

            break;
        }
    }

    fn next_token(&mut self) -> Result<Token> {
        let line = self.line;
        let col = self.col;
        let ch = self.source[self.pos];

        // Doc comment: ///
        if ch == b'/' && self.peek_at(1) == Some(b'/') && self.peek_at(2) == Some(b'/') {
            self.advance(); // /
            self.advance(); // /
            self.advance(); // /
            let start = self.pos;
            self.skip_line();
            let text = std::str::from_utf8(&self.source[start..self.pos])
                .map_err(|_| ParseError::InvalidUtf8(start))?;
            return Ok(Token {
                kind: TokenKind::DocComment,
                text: text.to_string(),
                line,
                col,
            });
        }

        // Symbols
        match ch {
            b'{' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::LBrace,
                    text: "{".into(),
                    line,
                    col,
                });
            }
            b'}' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::RBrace,
                    text: "}".into(),
                    line,
                    col,
                });
            }
            b'(' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::LParen,
                    text: "(".into(),
                    line,
                    col,
                });
            }
            b')' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::RParen,
                    text: ")".into(),
                    line,
                    col,
                });
            }
            b'[' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::LBracket,
                    text: "[".into(),
                    line,
                    col,
                });
            }
            b']' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::RBracket,
                    text: "]".into(),
                    line,
                    col,
                });
            }
            b':' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Colon,
                    text: ":".into(),
                    line,
                    col,
                });
            }
            b';' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Semicolon,
                    text: ";".into(),
                    line,
                    col,
                });
            }
            b',' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Comma,
                    text: ",".into(),
                    line,
                    col,
                });
            }
            b'=' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Eq,
                    text: "=".into(),
                    line,
                    col,
                });
            }
            b'+' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Plus,
                    text: "+".into(),
                    line,
                    col,
                });
            }
            b'-' => {
                self.advance();
                return Ok(Token {
                    kind: TokenKind::Minus,
                    text: "-".into(),
                    line,
                    col,
                });
            }
            _ => {}
        }

        // String literal
        if ch == b'"' || ch == b'\'' {
            return self.read_string(line, col);
        }

        // Numeric literal (starts with digit or dot-followed-by-digit)
        if ch.is_ascii_digit() {
            return self.read_number(line, col);
        }
        if ch == b'.' {
            if self.peek_at(1).is_some_and(|c| c.is_ascii_digit()) {
                return self.read_number(line, col);
            }
            // Plain dot
            self.advance();
            return Ok(Token {
                kind: TokenKind::Dot,
                text: ".".into(),
                line,
                col,
            });
        }

        // Identifier
        if ch.is_ascii_alphabetic() || ch == b'_' {
            return self.read_ident(line, col);
        }

        Err(ParseError::SyntaxError {
            line: line as usize,
            column: col as usize,
            context: format!("unexpected character '{}'", ch as char),
        })
    }

    fn read_ident(&mut self, line: u32, col: u32) -> Result<Token> {
        let start = self.pos;
        while self.pos < self.source.len()
            && (self.source[self.pos].is_ascii_alphanumeric() || self.source[self.pos] == b'_')
        {
            self.advance();
        }
        let text = std::str::from_utf8(&self.source[start..self.pos])
            .map_err(|_| ParseError::InvalidUtf8(start))?;
        Ok(Token {
            kind: TokenKind::Ident,
            text: text.to_string(),
            line,
            col,
        })
    }

    /// Read the rest of a number such as `0x1.8p3`, whose integer digits from
    /// `start` are read. The token has the value in decimal.
    fn read_hex_float(&mut self, start: usize, line: u32, col: u32) -> Result<Token> {
        let invalid = || ParseError::SyntaxError {
            line: line as usize,
            column: col as usize,
            context: "a hexadecimal float is written like 0x1.8p3".to_string(),
        };
        let mut digits = self.source[start + 2..self.pos].to_vec();
        let mut exponent = 0i32;
        if self.source.get(self.pos) == Some(&b'.') {
            self.advance();
            while let Some(digit) = self.source.get(self.pos).filter(|c| c.is_ascii_hexdigit()) {
                digits.push(*digit);
                exponent = exponent.saturating_sub(4);
                self.advance();
            }
        }
        if digits.is_empty() {
            return Err(invalid());
        }
        if !matches!(self.source.get(self.pos), Some(b'p' | b'P')) {
            return Err(invalid());
        }
        self.advance();
        let exponent_start = self.pos;
        if matches!(self.source.get(self.pos), Some(b'+' | b'-')) {
            self.advance();
        }
        while self.source.get(self.pos).is_some_and(u8::is_ascii_digit) {
            self.advance();
        }
        let text = String::from_utf8_lossy(&self.source[exponent_start..self.pos]);
        let power: i32 = text.parse().map_err(|_| invalid())?;
        exponent = exponent.saturating_add(power);
        let mantissa = digits.iter().fold(0.0, |value, digit| {
            value * 16.0 + f64::from(char::from(*digit).to_digit(16).unwrap_or(0))
        });
        // In two steps, since the power alone may be out of range.
        let half = exponent / 2;
        let value = mantissa * 2f64.powi(half) * 2f64.powi(exponent - half);
        Ok(Token {
            kind: TokenKind::FloatLit,
            text: format!("{value:?}"),
            line,
            col,
        })
    }

    fn read_number(&mut self, line: u32, col: u32) -> Result<Token> {
        let start = self.pos;
        let mut is_float = false;

        // Check for hex prefix
        if self.source[self.pos] == b'0' && self.peek_at(1).is_some_and(|c| c == b'x' || c == b'X')
        {
            self.advance(); // 0
            self.advance(); // x/X
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_hexdigit() {
                self.advance();
            }
            let is_float = matches!(self.source.get(self.pos), Some(b'.' | b'p' | b'P'));
            if is_float {
                return self.read_hex_float(start, line, col);
            }
            let text = std::str::from_utf8(&self.source[start..self.pos])
                .map_err(|_| ParseError::InvalidUtf8(start))?;
            return Ok(Token {
                kind: TokenKind::IntLit,
                text: text.to_string(),
                line,
                col,
            });
        }

        // Decimal digits before dot
        while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
            self.advance();
        }

        // Check for dot (float)
        if self.pos < self.source.len()
            && self.source[self.pos] == b'.'
            && self
                .peek_at(1)
                .is_some_and(|c| c.is_ascii_digit() || c == b'e' || c == b'E')
        {
            is_float = true;
            self.advance(); // .
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                self.advance();
            }
        } else if self.pos < self.source.len() && self.source[self.pos] == b'.' && start == self.pos
        // started with dot (e.g., .5)
        {
            // This case is handled by the initial dot check, but just in case
            is_float = true;
            self.advance(); // .
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                self.advance();
            }
        } else if self.pos < self.source.len() && self.source[self.pos] == b'.' {
            // Dot followed by non-digit and non-exponent -- could be a plain dot after a number
            // e.g., `3.` or `0.` -- treat as float if we already consumed digits
            if self.pos > start {
                // We have digits before the dot -- check if this is a float like `3.0` or just `3.`
                // Look ahead: if dot is followed by nothing numeric/exponent, don't consume it
                // Actually FBS grammar: `decimals "." [decimals] [exponent]` -- so `3.` is valid float
                is_float = true;
                self.advance(); // .
                while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                    self.advance();
                }
            }
        }

        // Check for exponent (float)
        if self.pos < self.source.len()
            && (self.source[self.pos] == b'e' || self.source[self.pos] == b'E')
        {
            is_float = true;
            self.advance(); // e/E
            if self.pos < self.source.len()
                && (self.source[self.pos] == b'+' || self.source[self.pos] == b'-')
            {
                self.advance(); // +/-
            }
            while self.pos < self.source.len() && self.source[self.pos].is_ascii_digit() {
                self.advance();
            }
        }

        let text = std::str::from_utf8(&self.source[start..self.pos])
            .map_err(|_| ParseError::InvalidUtf8(start))?;
        Ok(Token {
            kind: if is_float {
                TokenKind::FloatLit
            } else {
                TokenKind::IntLit
            },
            text: text.to_string(),
            line,
            col,
        })
    }

    fn read_string(&mut self, line: u32, col: u32) -> Result<Token> {
        let quote = self.advance(); // opening quote
        let mut content = String::new();

        loop {
            if self.pos >= self.source.len() {
                return Err(ParseError::SyntaxError {
                    line: line as usize,
                    column: col as usize,
                    context: "unterminated string literal".into(),
                });
            }
            let ch = self.source[self.pos];
            if ch == quote {
                self.advance(); // closing quote
                break;
            }
            if ch == b'\\' {
                // Escape sequence -- preserve as-is in the token text
                content.push(self.advance() as char); // backslash
                if self.pos < self.source.len() {
                    content.push(self.advance() as char); // escaped char
                                                          // For multi-char escapes (hex, unicode, octal), consume the rest
                    let escaped = content.as_bytes()[content.len() - 1];
                    match escaped {
                        b'x' => {
                            // \xHH
                            for _ in 0..2 {
                                if self.pos < self.source.len()
                                    && self.source[self.pos].is_ascii_hexdigit()
                                {
                                    content.push(self.advance() as char);
                                }
                            }
                        }
                        b'u' => {
                            // \uHHHH
                            for _ in 0..4 {
                                if self.pos < self.source.len()
                                    && self.source[self.pos].is_ascii_hexdigit()
                                {
                                    content.push(self.advance() as char);
                                }
                            }
                        }
                        b'U' => {
                            // \UHHHHHHHH
                            for _ in 0..8 {
                                if self.pos < self.source.len()
                                    && self.source[self.pos].is_ascii_hexdigit()
                                {
                                    content.push(self.advance() as char);
                                }
                            }
                        }
                        b'0'..=b'7' => {
                            // Octal: up to 2 more digits
                            for _ in 0..2 {
                                if self.pos < self.source.len()
                                    && self.source[self.pos] >= b'0'
                                    && self.source[self.pos] <= b'7'
                                {
                                    content.push(self.advance() as char);
                                } else {
                                    break;
                                }
                            }
                        }
                        _ => {
                            // Simple escape like \n, \t, \\, \", etc.
                        }
                    }
                }
            } else if ch == b'\n' {
                // Newlines inside strings -- advance tracking but include in content
                content.push(self.advance() as char);
            } else {
                // One character, which may have several bytes.
                let start = self.pos;
                self.advance();
                while self.source.get(self.pos).is_some_and(|b| b & 0xC0 == 0x80) {
                    self.advance();
                }
                let text = std::str::from_utf8(&self.source[start..self.pos])
                    .map_err(|_| ParseError::InvalidUtf8(start))?;
                content.push_str(text);
            }
        }

        Ok(Token {
            kind: TokenKind::StringLit,
            text: content,
            line,
            col,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_non_ascii_characters_of_strings() {
        // Arrange
        let source = "\"\u{e9}\u{6f22} x\"";

        // Act
        let tokens = tokenize(source).unwrap();

        // Assert
        assert_eq!(tokens[0].text, "\u{e9}\u{6f22} x");
    }

    #[test]
    fn test_basic_tokens() {
        let tokens = tokenize("table Foo { x: int; }").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Ident);
        assert_eq!(tokens[0].text, "table");
        assert_eq!(tokens[1].kind, TokenKind::Ident);
        assert_eq!(tokens[1].text, "Foo");
        assert_eq!(tokens[2].kind, TokenKind::LBrace);
        assert_eq!(tokens[3].kind, TokenKind::Ident);
        assert_eq!(tokens[3].text, "x");
        assert_eq!(tokens[4].kind, TokenKind::Colon);
        assert_eq!(tokens[5].kind, TokenKind::Ident);
        assert_eq!(tokens[5].text, "int");
        assert_eq!(tokens[6].kind, TokenKind::Semicolon);
        assert_eq!(tokens[7].kind, TokenKind::RBrace);
        assert_eq!(tokens[8].kind, TokenKind::Eof);
    }

    #[test]
    fn test_doc_comment() {
        let tokens = tokenize("/// hello world\ntable T {}").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::DocComment);
        assert_eq!(tokens[0].text, " hello world");
        assert_eq!(tokens[0].line, 1);
        assert_eq!(tokens[0].col, 1);
        assert_eq!(tokens[1].kind, TokenKind::Ident);
        assert_eq!(tokens[1].text, "table");
        assert_eq!(tokens[1].line, 2);
    }

    #[test]
    fn test_skip_regular_comment() {
        let tokens = tokenize("// comment\ntable T {}").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Ident);
        assert_eq!(tokens[0].text, "table");
    }

    #[test]
    fn test_skip_block_comment() {
        let tokens = tokenize("/* block */table T {}").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Ident);
        assert_eq!(tokens[0].text, "table");
    }

    #[test]
    fn hexadecimal_floats_become_decimal() {
        // Act
        let tokens = tokenize("0x1.8p3 0x.8p0 0XAp-1").unwrap();

        // Assert
        let texts: Vec<_> = tokens[..3].iter().map(|token| &token.text).collect();
        assert_eq!(texts, ["12.0", "0.5", "5.0"]);
        assert!(tokens[..3].iter().all(|t| t.kind == TokenKind::FloatLit));
    }

    #[test]
    fn a_hexadecimal_float_needs_digits_and_an_exponent() {
        // Act
        let results = ["0x1p", "0x1.8", "0x.p1"].map(tokenize);

        // Assert
        assert!(results.iter().all(|result| result.is_err()));
    }

    #[test]
    fn test_numbers() {
        let tokens = tokenize("42 0xFF 3.14 1e10 .5").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::IntLit);
        assert_eq!(tokens[0].text, "42");
        assert_eq!(tokens[1].kind, TokenKind::IntLit);
        assert_eq!(tokens[1].text, "0xFF");
        assert_eq!(tokens[2].kind, TokenKind::FloatLit);
        assert_eq!(tokens[2].text, "3.14");
        assert_eq!(tokens[3].kind, TokenKind::FloatLit);
        assert_eq!(tokens[3].text, "1e10");
        assert_eq!(tokens[4].kind, TokenKind::FloatLit);
        assert_eq!(tokens[4].text, ".5");
    }

    #[test]
    fn test_string_literal() {
        let tokens = tokenize(r#""hello \"world\"""#).unwrap();
        assert_eq!(tokens[0].kind, TokenKind::StringLit);
        assert_eq!(tokens[0].text, r#"hello \"world\""#);
    }

    #[test]
    fn test_single_quoted_string() {
        let tokens = tokenize("'hello'").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::StringLit);
        assert_eq!(tokens[0].text, "hello");
    }

    #[test]
    fn a_carriage_return_ends_a_comment() {
        // Arrange
        let source = "// a\r/// b\r\ntable";

        // Act
        let tokens = tokenize(source).unwrap();

        // Assert
        let texts: Vec<_> = tokens.iter().map(|token| token.text.as_str()).collect();
        assert_eq!(texts, [" b", "table", ""]);
    }

    #[test]
    fn test_positions() {
        let tokens = tokenize("table Foo {\n  x: int;\n}").unwrap();
        // table at (1,1)
        assert_eq!((tokens[0].line, tokens[0].col), (1, 1));
        // Foo at (1,7)
        assert_eq!((tokens[1].line, tokens[1].col), (1, 7));
        // { at (1,11)
        assert_eq!((tokens[2].line, tokens[2].col), (1, 11));
        // x at (2,3)
        assert_eq!((tokens[3].line, tokens[3].col), (2, 3));
        // : at (2,4)
        assert_eq!((tokens[4].line, tokens[4].col), (2, 4));
        // int at (2,6)
        assert_eq!((tokens[5].line, tokens[5].col), (2, 6));
    }

    #[test]
    fn test_dot_vs_float() {
        let tokens = tokenize("Foo.Bar .5 3.14").unwrap();
        assert_eq!(tokens[0].kind, TokenKind::Ident);
        assert_eq!(tokens[0].text, "Foo");
        assert_eq!(tokens[1].kind, TokenKind::Dot);
        assert_eq!(tokens[2].kind, TokenKind::Ident);
        assert_eq!(tokens[2].text, "Bar");
        assert_eq!(tokens[3].kind, TokenKind::FloatLit);
        assert_eq!(tokens[3].text, ".5");
        assert_eq!(tokens[4].kind, TokenKind::FloatLit);
        assert_eq!(tokens[4].text, "3.14");
    }
}
