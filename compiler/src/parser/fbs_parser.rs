use std::collections::HashSet;
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};
#[cfg(target_arch = "wasm32")]
use web_time::{Duration, Instant};

use crate::parser::base_type::{base_type_size, lookup_base_type};
use crate::parser::error::{ParseError, Result};
use crate::parser::tokenizer::{tokenize_bytes, Token, TokenKind};
use crate::schema::{self as schema, BaseType};

/// Maximum input size in bytes (10 MB).
const MAX_INPUT_SIZE: usize = 10 * 1024 * 1024;

/// Maximum time allowed for parsing (10 seconds).
const PARSE_TIMEOUT: Duration = Duration::from_secs(10);

// ---------------------------------------------------------------------------
// Parser output: parsed schema + side-channel state
// ---------------------------------------------------------------------------

/// State accumulated during parsing that is not part of the Schema
/// itself but is needed by downstream passes (semantic analysis).
#[derive(Debug, Default, Clone)]
pub struct ParserState {
    pub root_type_name: Option<String>,
    /// The namespace that was active when `root_type` was declared.
    pub root_type_namespace: Option<String>,
    pub root_type_span: Option<schema::Span>,
    pub file_ident_span: Option<schema::Span>,
    pub declared_attributes: Vec<String>,
    /// The `native_include` statements, in order.
    pub native_includes: Vec<String>,
    /// The namespace that was active at the end of the file.
    pub last_namespace: Option<schema::Namespace>,
    /// The `namespace` statements, except for `namespace;`.
    pub namespaces: Vec<String>,
    /// The number of `include` statements before each `native_include`.
    pub includes_before_native: Vec<usize>,
}

/// Result of parsing a single `.fbs` file.
pub struct ParseOutput {
    pub schema: schema::Schema,
    pub state: ParserState,
}

/// An error at `token`.
fn syntax_error(token: &Token<'_>, context: String) -> ParseError {
    ParseError::SyntaxError {
        line: token.line as usize,
        column: token.col as usize,
        context,
    }
}

/// What a syntax error says, in the words of upstream.
fn expectation(expected: &str, found: &Token<'_>) -> String {
    let found = match found.kind {
        TokenKind::Ident => found.text.to_string(),
        _ => found.kind.to_string(),
    };
    format!("expecting: {expected} instead got: {found}")
}

// ---------------------------------------------------------------------------
// FbsParser
// ---------------------------------------------------------------------------

pub struct FbsParser<'src> {
    source: &'src [u8],
    file_name: Option<Arc<str>>,
    /// Without the doc comments.
    tokens: Vec<Token<'src>>,
    /// The doc comments, each with the index of the token after it.
    docs: Vec<(usize, Token<'src>)>,
    pos: usize,
    schema: schema::Schema,
    state: ParserState,
    namespace: Option<schema::Namespace>,
    /// The full names of the types so far, with whether it is an enum or union.
    declared: HashSet<(String, bool)>,
    deadline: Option<Instant>,
}

impl<'src> FbsParser<'src> {
    pub fn new(source: &'src str) -> Self {
        Self::from_bytes(source.as_bytes())
    }

    /// Parse a source that is UTF-8 except perhaps in comments.
    pub fn from_bytes(source: &'src [u8]) -> Self {
        Self {
            source,
            file_name: None,
            tokens: Vec::new(),
            docs: Vec::new(),
            pos: 0,
            schema: schema::Schema::default(),
            state: ParserState::default(),
            namespace: None,
            declared: HashSet::new(),
            deadline: None,
        }
    }

    pub fn with_file_name(mut self, file_name: String) -> Self {
        self.file_name = Some(file_name.into());
        self
    }

    /// Parse the source and return the schema + parser state.
    pub fn parse(self) -> Result<ParseOutput> {
        match self.parse_until_error() {
            (output, None) => Ok(output),
            (_, Some(error)) => Err(error),
        }
    }

    /// Parse the source up to the first error, and return the declarations
    /// before it as well.
    pub fn parse_until_error(mut self) -> (ParseOutput, Option<ParseError>) {
        let result = self.parse_declarations();
        self.state.last_namespace = self.namespace;
        let output = ParseOutput {
            schema: self.schema,
            state: self.state,
        };
        (output, result.err())
    }

    fn parse_declarations(&mut self) -> Result<()> {
        if self.source.len() > MAX_INPUT_SIZE {
            return Err(ParseError::InputTooLarge {
                size: self.source.len(),
                max: MAX_INPUT_SIZE,
            });
        }

        self.deadline = Some(Instant::now() + PARSE_TIMEOUT);
        for token in tokenize_bytes(self.source)? {
            if token.kind == TokenKind::DocComment {
                self.docs.push((self.tokens.len(), token));
            } else {
                self.tokens.push(token);
            }
        }

        while !self.at_eof() {
            self.check_timeout()?;
            let doc_comments = self.doc_comments();

            let span_token = if !doc_comments.is_empty() {
                // Span starts at first doc comment
                doc_comments[0].clone()
            } else {
                self.peek().clone()
            };

            match self.peek_text() {
                "include" => self.parse_include()?,
                "native_include" => self.parse_native_include()?,
                "namespace" => self.parse_namespace()?,
                "table" | "struct" => self.parse_type_decl(doc_comments, &span_token)?,
                "enum" => self.parse_enum_decl(doc_comments, &span_token)?,
                "union" => self.parse_union_decl(doc_comments, &span_token)?,
                "root_type" => self.parse_root_decl()?,
                "file_extension" => self.parse_file_extension()?,
                "file_identifier" => self.parse_file_identifier()?,
                "attribute" => self.parse_attribute_decl()?,
                "rpc_service" => self.parse_rpc_decl(doc_comments, &span_token)?,
                other => {
                    return Err(ParseError::UnexpectedContent {
                        found: other.to_string(),
                        context: "unknown top-level declaration".to_string(),
                    });
                }
            }
        }

        Ok(())
    }

    // -----------------------------------------------------------------------
    // Timeout guard
    // -----------------------------------------------------------------------

    fn check_timeout(&self) -> Result<()> {
        if let Some(deadline) = self.deadline {
            if Instant::now() > deadline {
                return Err(ParseError::ParseTimeout);
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Token navigation
    // -----------------------------------------------------------------------

    fn peek(&self) -> &Token<'src> {
        &self.tokens[self.pos]
    }

    fn peek_text(&self) -> &str {
        &self.tokens[self.pos].text
    }

    fn peek_kind(&self) -> TokenKind {
        self.tokens[self.pos].kind
    }

    fn at_eof(&self) -> bool {
        self.tokens[self.pos].kind == TokenKind::Eof
    }

    fn advance(&mut self) -> &Token<'src> {
        let tok = &self.tokens[self.pos];
        if tok.kind != TokenKind::Eof {
            self.pos += 1;
        }
        tok
    }

    fn expect_kind(&mut self, kind: TokenKind) -> Result<&Token<'src>> {
        let tok = &self.tokens[self.pos];
        if tok.kind != kind {
            return Err(syntax_error(tok, expectation(&kind.to_string(), tok)));
        }
        self.pos += 1;
        Ok(&self.tokens[self.pos - 1])
    }

    fn expect_ident(&mut self, keyword: &str) -> Result<&Token<'src>> {
        let tok = &self.tokens[self.pos];
        if tok.kind != TokenKind::Ident || tok.text != keyword {
            return Err(syntax_error(tok, expectation(keyword, tok)));
        }
        self.pos += 1;
        Ok(&self.tokens[self.pos - 1])
    }

    /// Read the next token as any identifier (including keywords used as names).
    fn expect_ident_any(&mut self) -> Result<&Token<'src>> {
        let tok = &self.tokens[self.pos];
        if tok.kind != TokenKind::Ident {
            return Err(syntax_error(tok, expectation("identifier", tok)));
        }
        self.pos += 1;
        Ok(&self.tokens[self.pos - 1])
    }

    fn get_span(&self, token: &Token<'src>) -> schema::Span {
        schema::Span::new(self.file_name.clone(), token.line, token.col)
    }

    fn set_namespace(&self, obj: &mut impl HasNamespace) {
        if let Some(ns) = &self.namespace {
            obj.set_namespace(ns.clone());
        }
    }

    // -----------------------------------------------------------------------
    // Doc comment collection
    // -----------------------------------------------------------------------

    /// The doc comments in front of the next token. Those in front of a token
    /// that starts no declaration, field or value are ignored, as upstream does.
    fn doc_comments(&self) -> Vec<Token<'src>> {
        let start = self.docs.partition_point(|(next, _)| *next < self.pos);
        let docs = self.docs[start..].iter();
        docs.take_while(|(next, _)| *next == self.pos)
            .map(|(_, doc)| doc.clone())
            .collect()
    }

    fn make_documentation(doc_tokens: &[Token<'src>]) -> Option<schema::Documentation> {
        if doc_tokens.is_empty() {
            return None;
        }
        let doc = schema::Documentation {
            lines: doc_tokens.iter().map(|t| t.text.to_string()).collect(),
        };
        Some(doc)
    }

    // -----------------------------------------------------------------------
    // Include
    // -----------------------------------------------------------------------

    fn parse_include(&mut self) -> Result<()> {
        self.expect_ident("include")?;
        let name_tok = self.expect_kind(TokenKind::StringLit)?;
        let filename = unescape_string(&name_tok.text)?;
        self.expect_kind(TokenKind::Semicolon)?;
        let sf = schema::SchemaFile {
            filename: Some(filename),
            ..Default::default()
        };
        self.schema.fbs_files.push(sf);
        Ok(())
    }

    fn parse_native_include(&mut self) -> Result<()> {
        self.expect_ident("native_include")?;
        let name = unescape_string(&self.expect_kind(TokenKind::StringLit)?.text)?;
        self.state.native_includes.push(name);
        self.state
            .includes_before_native
            .push(self.schema.fbs_files.len());
        self.expect_kind(TokenKind::Semicolon)?;
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Namespace
    // -----------------------------------------------------------------------

    fn parse_namespace(&mut self) -> Result<()> {
        self.expect_ident("namespace")?;
        // `namespace;` goes back to the root namespace.
        self.namespace = match self.peek_kind() {
            TokenKind::Semicolon => None,
            _ => Some(schema::Namespace {
                namespace: Some(self.parse_full_ident()?),
            }),
        };
        self.state.last_namespace = self.namespace.clone();
        let name = self.namespace.as_ref();
        let name = name.and_then(|namespace| namespace.namespace.clone());
        self.state.namespaces.extend(name);
        self.expect_kind(TokenKind::Semicolon)?;
        Ok(())
    }

    /// Enter the name of a type. Like upstream, only look for others of its kind
    /// here; the analyzer finds the rest, and those in other files.
    fn declare_type(&mut self, name: &Token<'src>, is_enum: bool) -> Result<()> {
        let full_name = self.full_name(&name.text);
        if self.declared.insert((full_name.clone(), is_enum)) {
            return Ok(());
        }
        let kind = if is_enum { "enum" } else { "datatype" };
        let context = format!("{kind} already exists: {full_name}");
        Err(syntax_error(name, context))
    }

    /// `name` in the current namespace.
    fn full_name(&self, name: &str) -> String {
        let namespace = self.namespace.as_ref().and_then(|n| n.namespace.as_deref());
        match namespace {
            Some(namespace) => [namespace, ".", name].concat(),
            None => name.to_string(),
        }
    }

    /// Parse a dotted identifier like `Foo.Bar.Baz`.
    fn parse_full_ident(&mut self) -> Result<String> {
        let first = self.expect_ident_any()?;
        let mut result = first.text.to_string();
        while self.peek_kind() == TokenKind::Dot {
            self.advance(); // .
            let next = self.expect_ident_any()?;
            result.push('.');
            result.push_str(&next.text);
        }
        Ok(result)
    }

    // -----------------------------------------------------------------------
    // Type declaration (table / struct)
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_type_decl(&mut self, doc: Vec<Token<'src>>, span_token: &Token<'src>) -> Result<()> {
        let mut obj = schema::Object::default();
        obj.span = Some(self.get_span(span_token));
        obj.documentation = Self::make_documentation(&doc);

        let kind_tok = self.advance();
        obj.is_struct = kind_tok.text == "struct";

        let name = self.expect_ident_any()?.clone();
        self.declare_type(&name, false)?;
        obj.name = Some(name.text.into_owned());

        self.set_namespace(&mut obj);

        // Optional metadata
        obj.attributes = self.parse_optional_metadata()?;

        self.expect_kind(TokenKind::LBrace)?;

        while self.peek_kind() != TokenKind::RBrace && !self.at_eof() {
            let field_docs = self.doc_comments();
            let field_span_token = if !field_docs.is_empty() {
                field_docs[0].clone()
            } else {
                self.peek().clone()
            };
            obj.fields
                .push(self.parse_field(field_docs, &field_span_token, obj.is_struct)?);
        }

        self.expect_kind(TokenKind::RBrace)?;

        self.schema.objects.push(obj);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Field
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_field(
        &mut self,
        doc: Vec<Token<'src>>,
        span_token: &Token<'src>,
        in_struct: bool,
    ) -> Result<schema::Field> {
        let mut field = schema::Field::default();
        field.span = Some(self.get_span(span_token));
        field.documentation = Self::make_documentation(&doc);

        let name_tok = self.expect_ident_any()?;
        field.name = Some(name_tok.text.to_string());

        self.expect_kind(TokenKind::Colon)?;

        // Type
        field.type_ = Some(self.parse_type()?);

        // Optional default value
        if self.peek_kind() == TokenKind::Eq {
            self.advance(); // =
            self.parse_default_value(&mut field)?;
        }

        // Optional metadata
        let attrs = self.parse_optional_metadata()?;
        if let Some(ref attrs) = attrs {
            self.apply_system_attributes(&mut field, attrs, in_struct)?;
        }
        field.attributes = attrs;

        self.expect_kind(TokenKind::Semicolon)?;

        Ok(field)
    }

    fn apply_system_attributes(
        &self,
        field: &mut schema::Field,
        attrs: &schema::Attributes,
        in_struct: bool,
    ) -> Result<()> {
        for entry in &attrs.entries {
            let key = entry.key.as_deref().unwrap_or("");
            match key {
                "required" => field.is_required = true,
                "optional" => field.is_optional = true,
                "deprecated" => field.is_deprecated = true,
                "key" => field.is_key = true,
                "offset64" | "vector64" => {
                    // The analyzer checks the other types, when it knows them.
                    let ty = field.type_.as_ref();
                    let ty = ty.filter(|ty| ty.base_type == Some(BaseType::BASE_TYPE_VECTOR));
                    let element = ty.and_then(|ty| ty.unresolved_name.as_ref());
                    let is_enum =
                        |name: &String| self.declared.contains(&(self.full_name(name), true));
                    if element.is_some_and(is_enum) {
                        return Err(ParseError::UnexpectedContent {
                            found: field.name.clone().unwrap_or_default(),
                            context: "only vectors of scalars are allowed to be 64-bit."
                                .to_string(),
                        });
                    }
                }
                // The fields of a struct are always in the order of the schema.
                "id" if in_struct => {}
                "id" => {
                    let val_str =
                        entry
                            .value
                            .as_deref()
                            .ok_or_else(|| ParseError::UnexpectedContent {
                                found: "id without value".into(),
                                context: "id attribute requires a numeric value".into(),
                            })?;
                    let id: u32 = val_str.parse().map_err(|e: std::num::ParseIntError| {
                        ParseError::InvalidInteger {
                            value: val_str.into(),
                            reason: e.to_string(),
                        }
                    })?;
                    field.id = Some(id);
                }
                _ => {} // user-defined attributes: kept in attributes list
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Type parsing
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_type(&mut self) -> Result<schema::Type> {
        let mut fb_type = schema::Type::default();
        let type_start = self.peek().clone();
        fb_type.span = Some(self.get_span(&type_start));

        // Check for vector/array: [type] or [type:length]
        if self.peek_kind() == TokenKind::LBracket {
            self.advance(); // [
            let element_type = self.parse_type()?;
            if matches!(
                element_type.base_type,
                Some(BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_ARRAY)
            ) {
                return Err(syntax_error(
                    self.peek(),
                    "nested vector types are not supported (wrap the inner one in a table)"
                        .to_string(),
                ));
            }

            if self.peek_kind() == TokenKind::Colon {
                // Fixed-length array: [type:N]
                self.advance(); // :
                let len_tok = self.expect_kind(TokenKind::IntLit)?;
                let len_text = &len_tok.text;
                let fixed_len = parse_int_literal(len_text)?;
                if fixed_len < 0 || fixed_len > u32::MAX as i64 {
                    return Err(ParseError::InvalidInteger {
                        value: len_text.to_string(),
                        reason: format!(
                            "fixed array length must be 0..{}, got {fixed_len}",
                            u32::MAX
                        ),
                    });
                }
                fb_type.base_type = Some(BaseType::BASE_TYPE_ARRAY);
                fb_type.fixed_length = Some(fixed_len as u32);
            } else {
                // Variable-length vector: [type]
                fb_type.base_type = Some(BaseType::BASE_TYPE_VECTOR);
            }

            fb_type.element_type = element_type.base_type;
            fb_type.element_size = element_type.base_size;
            fb_type.unresolved_name = element_type.unresolved_name;
            fb_type.base_size = Some(4); // uoffset_t

            self.expect_kind(TokenKind::RBracket)?;
            return Ok(fb_type);
        }

        // Scalar or user-defined type
        if self.peek_kind() != TokenKind::Ident {
            return Err(syntax_error(self.peek(), "illegal type syntax".to_string()));
        }
        let tok = self.expect_ident_any()?;
        let type_text = tok.text.to_string();

        // Check for dotted type name (e.g., Foo.Bar)
        if self.peek_kind() == TokenKind::Dot {
            let mut full_name = type_text;
            while self.peek_kind() == TokenKind::Dot {
                self.advance(); // .
                let next = self.expect_ident_any()?;
                full_name.push('.');
                full_name.push_str(&next.text);
            }
            fb_type.base_type = Some(BaseType::BASE_TYPE_TABLE);
            fb_type.base_size = Some(4);
            fb_type.unresolved_name = Some(full_name);
            return Ok(fb_type);
        }

        // Try scalar type
        if let Some(bt) = lookup_base_type(&type_text) {
            fb_type.base_type = Some(bt);
            if let Some(size) = base_type_size(bt) {
                fb_type.base_size = Some(size);
            }
        } else {
            // User-defined type (single identifier)
            fb_type.base_type = Some(BaseType::BASE_TYPE_TABLE);
            fb_type.base_size = Some(4);
            fb_type.unresolved_name = Some(type_text);
        }

        Ok(fb_type)
    }

    // -----------------------------------------------------------------------
    // Default values
    // -----------------------------------------------------------------------

    fn parse_default_value(&mut self, field: &mut schema::Field) -> Result<()> {
        // `[]` and string defaults share `default_string`, so the kind of the
        // default has to be checked here, against the declared type.
        let base_type = field.type_.as_ref().and_then(|t| t.base_type);
        let mismatch = match (base_type, self.peek_kind()) {
            (Some(BaseType::BASE_TYPE_VECTOR), TokenKind::LBracket) => None,
            (Some(BaseType::BASE_TYPE_VECTOR), _) => {
                Some("type mismatch, a vector default must be []".to_string())
            }
            (Some(BaseType::BASE_TYPE_STRING), TokenKind::StringLit) => None,
            (Some(BaseType::BASE_TYPE_STRING), _) if self.peek_text() == "null" => None,
            (Some(BaseType::BASE_TYPE_STRING), TokenKind::LBracket) => {
                Some("Cannot assign token starting with '[' to value of <string> type.".to_string())
            }
            (Some(BaseType::BASE_TYPE_STRING), _) => {
                Some(expectation("string constant", self.peek()))
            }
            (_, TokenKind::LBracket) => Some("only a vector can have the default []".to_string()),
            _ => None,
        };
        if let Some(reason) = mismatch {
            let name = field.name.as_deref().unwrap_or("<unknown>");
            let context = format!("{reason} (field '{name}')");
            return Err(syntax_error(self.peek(), context));
        }

        // Check for empty array default `[]`
        if self.peek_kind() == TokenKind::LBracket {
            self.advance(); // [
            if self.peek_kind() == TokenKind::RBracket {
                self.advance(); // ]
                field.default_string = Some(String::new());
                return Ok(());
            }
            // Non-empty array default
            return Err(ParseError::UnexpectedContent {
                found: format!("[{}...", self.peek_text()),
                context: format!(
                    "Expected `]`, only the default [] is supported for field '{}'",
                    field.name.as_deref().unwrap_or("<unknown>")
                ),
            });
        }

        // Check for object default `{}`
        if self.peek_kind() == TokenKind::LBrace {
            // Skip to matching `}`
            self.advance(); // {
            let mut depth = 1;
            while depth > 0 && !self.at_eof() {
                match self.peek_kind() {
                    TokenKind::LBrace => {
                        depth += 1;
                        self.advance();
                    }
                    TokenKind::RBrace => {
                        depth -= 1;
                        self.advance();
                    }
                    _ => {
                        self.advance();
                    }
                }
            }
            return Err(ParseError::UnexpectedContent {
                found: "{...}".to_string(),
                context: format!(
                    "non-empty array/object default values are not supported for field '{}'",
                    field.name.as_deref().unwrap_or("<unknown>")
                ),
            });
        }

        // Sign prefix
        let sign = match self.peek_kind() {
            TokenKind::Plus => {
                self.advance();
                "+"
            }
            TokenKind::Minus => {
                self.advance();
                "-"
            }
            _ => "",
        };

        // String default
        if self.peek_kind() == TokenKind::StringLit {
            let tok = self.advance();
            let text = unescape_string(&tok.text)?;
            // A builtin scalar may be written as a string, such as "5". The
            // default of an enum is a name, which is resolved later.
            let builtin_scalar =
                base_type.filter(|bt| bt.is_scalar() && !names_user_type(field.type_.as_ref()));
            if let Some(bt) = builtin_scalar {
                return set_scalar_default(field, bt, text.trim());
            }
            field.default_string = Some(text);
            return Ok(());
        }

        // Integer literal
        if self.peek_kind() == TokenKind::IntLit {
            let tok = self.advance();
            let text = format!("{}{}", sign, tok.text);
            return set_integer_default(field, &text);
        }

        // Float literal
        if self.peek_kind() == TokenKind::FloatLit {
            let tok = self.advance();
            let text = format!("{}{}", sign, tok.text);
            if let Ok(f) = parse_float(&text) {
                set_float_default(field, f, &text);
                return Ok(());
            }
        }

        // Identifier: true, false, nan, inf, infinity, enum value, null
        if self.peek_kind() == TokenKind::Ident {
            let tok = self.advance();
            let text = format!("{}{}", sign, tok.text);

            // The value of an enum may be called `false` or `nan`.
            if !names_user_type(field.type_.as_ref()) {
                if let "true" | "false" = text.as_str() {
                    field.default_integer = Some(i64::from(text == "true"));
                    return Ok(());
                }
                if let Ok(f) = parse_float(&text) {
                    set_float_default(field, f, &text);
                    return Ok(());
                }
            }

            // null
            if text == "null" {
                field.is_optional = true;
                return Ok(());
            }

            // Enum value reference (possibly dotted)
            let mut ident = text;
            while self.peek_kind() == TokenKind::Dot {
                self.advance(); // .
                let next = self.expect_ident_any()?;
                ident.push('.');
                ident.push_str(&next.text);
            }
            field.default_string = Some(ident);
            return Ok(());
        }

        Ok(())
    }

    // -----------------------------------------------------------------------
    // Enum declaration
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_enum_decl(&mut self, doc: Vec<Token<'src>>, span_token: &Token<'src>) -> Result<()> {
        let mut enum_decl = schema::Enum::default();
        enum_decl.span = Some(self.get_span(span_token));
        enum_decl.documentation = Self::make_documentation(&doc);

        self.expect_ident("enum")?;

        let name = self.expect_ident_any()?.clone();
        self.declare_type(&name, true)?;
        enum_decl.name = Some(name.text.into_owned());

        self.set_namespace(&mut enum_decl);

        // Underlying type: `enum Foo : byte`
        self.expect_kind(TokenKind::Colon)?;
        let type_tok = self.expect_ident_any()?.clone();
        let bt = lookup_base_type(&type_tok.text)
            .ok_or_else(|| ParseError::UnknownBaseType(type_tok.text.to_string()))?;
        if !bt.is_scalar()
            || matches!(
                bt,
                BaseType::BASE_TYPE_BOOL | BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE
            )
        {
            let context = "underlying enum type must be integral".to_string();
            return Err(syntax_error(&type_tok, context));
        }
        let mut underlying = schema::Type::default();
        underlying.base_type = Some(bt);
        enum_decl.underlying_type = Some(underlying);

        // Optional metadata
        enum_decl.attributes = self.parse_optional_metadata()?;

        self.expect_kind(TokenKind::LBrace)?;

        // Enum values: comma-separated
        let mut first = true;
        while self.peek_kind() != TokenKind::RBrace && !self.at_eof() {
            if !first {
                self.expect_kind(TokenKind::Comma)?;
                // Allow trailing comma
                if self.peek_kind() == TokenKind::RBrace {
                    break;
                }
            }
            first = false;

            // Doc comments for value
            let val_docs = self.doc_comments();
            let val_span_token = if !val_docs.is_empty() {
                val_docs[0].clone()
            } else {
                self.peek().clone()
            };

            let mut eval = schema::EnumVal::default();
            eval.span = Some(self.get_span(&val_span_token));
            eval.documentation = Self::make_documentation(&val_docs);

            let key_tok = self.expect_ident_any()?;
            eval.name = Some(key_tok.text.to_string());

            // Optional value: `= N`
            if self.peek_kind() == TokenKind::Eq {
                self.advance(); // =
                                // Handle sign
                let sign = match self.peek_kind() {
                    TokenKind::Minus => {
                        self.advance();
                        "-"
                    }
                    TokenKind::Plus => {
                        self.advance();
                        ""
                    }
                    _ => "",
                };
                let int_tok = self.expect_kind(TokenKind::IntLit)?;
                let text = format!("{}{}", sign, int_tok.text);
                let value = if bt == BaseType::BASE_TYPE_U_LONG {
                    // Stored as the `i64` with the same bits, like a default.
                    parse_wide_int(&text)
                        .and_then(|value| u64::try_from(value).map_err(|_| ()))
                        .map(|value| value as i64)
                } else {
                    parse_signed_int(&text)
                };
                let value = value.map_err(|()| ParseError::InvalidInteger {
                    value: text.clone(),
                    reason: format!("enum value does not fit {}", type_tok.text),
                })?;
                eval.value = Some(value);
            }

            // Optional metadata on enum value
            eval.attributes = self.parse_optional_metadata()?;

            enum_decl.values.push(eval);
        }

        self.expect_kind(TokenKind::RBrace)?;

        if enum_decl.values.is_empty() {
            // Like upstream, an enum always has a value.
            let mut none = schema::EnumVal::default();
            none.name = Some("NONE".to_string());
            enum_decl.values.push(none);
        }

        self.schema.enums.push(enum_decl);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Union declaration
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_union_decl(&mut self, doc: Vec<Token<'src>>, span_token: &Token<'src>) -> Result<()> {
        let mut union_decl = schema::Enum::default();
        union_decl.span = Some(self.get_span(span_token));
        union_decl.is_union = true;
        union_decl.documentation = Self::make_documentation(&doc);

        self.expect_ident("union")?;

        let name = self.expect_ident_any()?.clone();
        self.declare_type(&name, true)?;
        union_decl.name = Some(name.text.into_owned());

        self.set_namespace(&mut union_decl);

        // Optional explicit underlying type: `union Foo : uint { ... }`
        if self.peek_kind() == TokenKind::Colon {
            self.advance(); // :
            let type_tok = self.expect_ident_any()?;
            let bt = lookup_base_type(&type_tok.text)
                .ok_or_else(|| ParseError::UnknownBaseType(type_tok.text.to_string()))?;
            let mut underlying = schema::Type::default();
            // `ubyte` is what a union uses anyway.
            underlying.base_type = Some(match bt {
                BaseType::BASE_TYPE_U_BYTE => BaseType::BASE_TYPE_U_TYPE,
                other => other,
            });
            union_decl.underlying_type = Some(underlying);
        } else {
            // Default: UType (uint8 discriminator)
            let mut utype = schema::Type::default();
            utype.base_type = Some(BaseType::BASE_TYPE_U_TYPE);
            union_decl.underlying_type = Some(utype);
        }

        // Optional metadata
        union_decl.attributes = self.parse_optional_metadata()?;

        self.expect_kind(TokenKind::LBrace)?;

        // Add NONE sentinel at index 0
        let mut none_val = schema::EnumVal::default();
        none_val.name = Some("NONE".to_string());
        none_val.value = Some(0);
        union_decl.values.push(none_val);

        // Union fields
        let mut index = 1i64;
        let mut first = true;
        while self.peek_kind() != TokenKind::RBrace && !self.at_eof() {
            if !first {
                self.expect_kind(TokenKind::Comma)?;
                if self.peek_kind() == TokenKind::RBrace {
                    break;
                }
            }
            first = false;

            // Doc comments for variant
            let var_docs = self.doc_comments();
            let var_span_token = if !var_docs.is_empty() {
                var_docs[0].clone()
            } else {
                self.peek().clone()
            };

            let mut eval = schema::EnumVal::default();
            eval.span = Some(self.get_span(&var_span_token));
            eval.documentation = Self::make_documentation(&var_docs);
            eval.value = Some(index);

            // Parse variant key (full_ident)
            let key_text = self.parse_full_ident()?;
            eval.name = Some(key_text.clone());

            // Optional explicit type: `: Type`
            if self.peek_kind() == TokenKind::Colon {
                self.advance(); // :
                let variant_type = self.parse_type()?;
                eval.union_type = Some(variant_type);
            } else {
                // Positional: variant name IS the type name (no span)
                let mut variant_type = schema::Type::default();
                variant_type.base_type = Some(BaseType::BASE_TYPE_TABLE);
                variant_type.base_size = Some(4);
                variant_type.unresolved_name = Some(key_text);
                eval.union_type = Some(variant_type);
            }

            // Optional explicit discriminant value: `= N`
            if self.peek_kind() == TokenKind::Eq {
                self.advance(); // =
                let sign = match self.peek_kind() {
                    TokenKind::Minus => {
                        self.advance();
                        "-"
                    }
                    TokenKind::Plus => {
                        self.advance();
                        ""
                    }
                    _ => "",
                };
                let int_tok = self.expect_kind(TokenKind::IntLit)?;
                let text = format!("{}{}", sign, int_tok.text);
                let value = parse_signed_int(&text).map_err(|_| ParseError::InvalidInteger {
                    value: text.clone(),
                    reason: "union discriminant must be an integer".into(),
                })?;
                eval.value = Some(value);
                index = value; // Next auto-value follows this
            }

            // Optional metadata on union variant
            eval.attributes = self.parse_optional_metadata()?;

            union_decl.values.push(eval);
            index = index.saturating_add(1);
        }

        self.expect_kind(TokenKind::RBrace)?;

        self.schema.enums.push(union_decl);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Root type, file metadata, attribute declarations
    // -----------------------------------------------------------------------

    fn parse_root_decl(&mut self) -> Result<()> {
        let span_token = self.peek().clone();
        self.expect_ident("root_type")?;
        self.state.root_type_name = Some(self.parse_full_ident()?);
        self.state.root_type_span = Some(self.get_span(&span_token));
        self.state.root_type_namespace =
            self.namespace.as_ref().and_then(|ns| ns.namespace.clone());
        self.expect_kind(TokenKind::Semicolon)?;
        Ok(())
    }

    fn parse_file_extension(&mut self) -> Result<()> {
        self.expect_ident("file_extension")?;
        let tok = self.expect_kind(TokenKind::StringLit)?;
        self.schema.file_ext = Some(unescape_string(&tok.text)?);
        self.expect_kind(TokenKind::Semicolon)?;
        Ok(())
    }

    fn parse_file_identifier(&mut self) -> Result<()> {
        let span_token = self.peek().clone();
        self.expect_ident("file_identifier")?;
        let tok = self.expect_kind(TokenKind::StringLit)?;
        self.schema.file_ident = Some(unescape_string(&tok.text)?);
        self.state.file_ident_span = Some(self.get_span(&span_token));
        self.expect_kind(TokenKind::Semicolon)?;
        Ok(())
    }

    fn parse_attribute_decl(&mut self) -> Result<()> {
        self.expect_ident("attribute")?;
        let attr_name = self.parse_attribute_name()?;
        self.expect_kind(TokenKind::Semicolon)?;
        self.state.declared_attributes.push(attr_name);
        Ok(())
    }

    /// The name of an attribute: an identifier or a string.
    fn parse_attribute_name(&mut self) -> Result<String> {
        if self.peek_kind() == TokenKind::StringLit {
            return unescape_string(&self.advance().text);
        }
        Ok(self.expect_ident_any()?.text.to_string())
    }

    // -----------------------------------------------------------------------
    // RPC service
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_rpc_decl(&mut self, doc: Vec<Token<'src>>, span_token: &Token<'src>) -> Result<()> {
        let mut service = schema::Service::default();
        service.span = Some(self.get_span(span_token));
        service.documentation = Self::make_documentation(&doc);

        self.expect_ident("rpc_service")?;

        let name_tok = self.expect_ident_any()?;
        service.name = Some(name_tok.text.to_string());

        self.set_namespace(&mut service);
        service.attributes = self.parse_optional_metadata()?;

        self.expect_kind(TokenKind::LBrace)?;

        loop {
            let method_docs = self.doc_comments();
            // Upstream requires at least one method.
            if self.peek_kind() == TokenKind::RBrace && !service.calls.is_empty() {
                break;
            }
            let method_span_token = if !method_docs.is_empty() {
                method_docs[0].clone()
            } else {
                self.peek().clone()
            };
            service
                .calls
                .push(self.parse_rpc_method(method_docs, &method_span_token)?);
        }

        self.expect_kind(TokenKind::RBrace)?;

        self.schema.services.push(service);
        Ok(())
    }

    #[allow(clippy::field_reassign_with_default)]
    fn parse_rpc_method(
        &mut self,
        doc: Vec<Token<'src>>,
        span_token: &Token<'src>,
    ) -> Result<schema::RpcCall> {
        let mut call = schema::RpcCall::default();
        call.span = Some(self.get_span(span_token));
        call.documentation = Self::make_documentation(&doc);

        let name_tok = self.expect_ident_any()?;
        call.name = Some(name_tok.text.to_string());

        self.expect_kind(TokenKind::LParen)?;
        let mut req = schema::Object::default();
        req.name = Some(self.parse_full_ident()?);
        call.request = Some(req);
        self.expect_kind(TokenKind::RParen)?;

        self.expect_kind(TokenKind::Colon)?;

        let mut resp = schema::Object::default();
        resp.name = Some(self.parse_full_ident()?);
        call.response = Some(resp);

        call.attributes = self.parse_optional_metadata()?;

        self.expect_kind(TokenKind::Semicolon)?;

        Ok(call)
    }

    // -----------------------------------------------------------------------
    // Metadata (attributes in parentheses)
    // -----------------------------------------------------------------------

    #[allow(clippy::field_reassign_with_default)]
    fn parse_optional_metadata(&mut self) -> Result<Option<schema::Attributes>> {
        if self.peek_kind() != TokenKind::LParen {
            return Ok(None);
        }
        self.advance(); // (

        let mut attrs = schema::Attributes::default();
        let mut first = true;
        while self.peek_kind() != TokenKind::RParen && !self.at_eof() {
            if !first {
                self.expect_kind(TokenKind::Comma)?;
            }
            first = false;

            let key = self.parse_attribute_name()?;

            let value = if self.peek_kind() == TokenKind::Colon {
                self.advance(); // :
                Some(self.parse_single_value_text()?)
            } else {
                None
            };

            let mut entry = schema::KeyValue::default();
            entry.key = Some(key);
            entry.value = value;
            attrs.entries.push(entry);
        }

        self.expect_kind(TokenKind::RParen)?;

        Ok(Some(attrs))
    }

    /// Parse the value of an attribute. A string keeps its quotes, but not its
    /// escapes; see [`schema::unquoted`].
    fn parse_single_value_text(&mut self) -> Result<String> {
        // Sign prefix
        let sign = match self.peek_kind() {
            TokenKind::Plus => {
                self.advance();
                "+"
            }
            TokenKind::Minus => {
                self.advance();
                "-"
            }
            _ => "",
        };

        match self.peek_kind() {
            TokenKind::IntLit => {
                // Like upstream, `0x10` is written as `16`, and `007` as `7`.
                let value = parse_int_literal(&self.advance().text)?;
                let value = if sign == "-" { -value } else { value };
                Ok(value.to_string())
            }
            TokenKind::FloatLit => Ok(format!("{sign}{}", self.advance().text)),
            TokenKind::StringLit => {
                let tok = self.advance();
                Ok(format!("\"{}\"", unescape_string(&tok.text)?))
            }
            TokenKind::Ident => {
                let tok = self.advance();
                let mut text = format!("{}{}", sign, tok.text);
                // Handle dotted identifiers
                while self.peek_kind() == TokenKind::Dot {
                    self.advance(); // .
                    let next = self.expect_ident_any()?;
                    text.push('.');
                    text.push_str(&next.text);
                }
                Ok(text)
            }
            _ => {
                let tok = self.peek();
                Err(syntax_error(
                    tok,
                    format!("expected value, found '{}'", tok.text),
                ))
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Trait for setting namespace on different schema types
// ---------------------------------------------------------------------------

trait HasNamespace {
    fn set_namespace(&mut self, ns: schema::Namespace);
}

impl HasNamespace for schema::Object {
    fn set_namespace(&mut self, ns: schema::Namespace) {
        self.namespace = Some(ns);
    }
}

impl HasNamespace for schema::Enum {
    fn set_namespace(&mut self, ns: schema::Namespace) {
        self.namespace = Some(ns);
    }
}

impl HasNamespace for schema::Service {
    fn set_namespace(&mut self, ns: schema::Namespace) {
        self.namespace = Some(ns);
    }
}

// ---------------------------------------------------------------------------
// Free functions: numeric parsing, string unescaping
// ---------------------------------------------------------------------------

/// Parse an integer literal (decimal or hex), unsigned.
fn parse_int_literal(s: &str) -> Result<i64> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).map_err(|e| ParseError::InvalidInteger {
            value: s.into(),
            reason: e.to_string(),
        })
    } else {
        s.parse::<i64>().map_err(|e| ParseError::InvalidInteger {
            value: s.into(),
            reason: e.to_string(),
        })
    }
}

/// Parse an optionally signed decimal or hexadecimal integer that fits `i64`.
fn parse_signed_int(s: &str) -> std::result::Result<i64, ()> {
    i64::try_from(parse_wide_int(s)?).map_err(|_| ())
}

/// Like [`parse_signed_int`], but also covers the whole `u64` range.
fn parse_wide_int(s: &str) -> std::result::Result<i128, ()> {
    let s = s.trim();
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let magnitude = match digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        Some(hex) => u64::from_str_radix(hex, 16),
        None => digits.parse::<u64>(),
    }
    .map_err(|_| ())?;
    let value = i128::from(magnitude);
    Ok(if negative { -value } else { value })
}

fn names_user_type(ty: Option<&schema::Type>) -> bool {
    ty.is_some_and(|t| t.unresolved_name.is_some())
}

/// Store a bool or a number of type `base_type` as the default of `field`.
fn set_scalar_default(field: &mut schema::Field, base_type: BaseType, text: &str) -> Result<()> {
    match (base_type, text) {
        (BaseType::BASE_TYPE_BOOL, "true") => field.default_integer = Some(1),
        (BaseType::BASE_TYPE_BOOL, "false") => field.default_integer = Some(0),
        _ => set_integer_default(field, text)?,
    }
    Ok(())
}

/// Store the default of a float field, together with its text in the schema.
/// A text without a fraction or exponent gets `.0`, as in upstream `flatc`.
fn set_float_default(field: &mut schema::Field, value: f64, text: &str) {
    let is_number = !text
        .trim_start_matches([' ', '+', '-'])
        .starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
    let suffix = if is_number && !text.contains(['.', 'e', 'E', 'p', 'P']) {
        ".0"
    } else {
        ""
    };
    field.default_real = Some(value);
    field.default_float_text = Some(format!("{text}{suffix}"));
}

/// Store an integer literal as the default of `field`.
fn set_integer_default(field: &mut schema::Field, text: &str) -> Result<()> {
    let base_type = field.type_.as_ref().and_then(|t| t.base_type);
    let invalid = |reason: &str| ParseError::InvalidInteger {
        value: text.to_string(),
        reason: format!(
            "default of field '{}' {reason}",
            field.name.as_deref().unwrap_or("<unknown>")
        ),
    };
    match base_type {
        Some(BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE) => {
            // `f64` does not parse hexadecimal; those go through the integer.
            let value = parse_float(text)
                .or_else(|()| parse_wide_int(text).map(|value| value as f64))
                .map_err(|()| invalid("is not a number"))?;
            set_float_default(field, value, text);
        }
        Some(BaseType::BASE_TYPE_U_LONG) => {
            let value = parse_wide_int(text)
                .ok()
                .and_then(|value| u64::try_from(value).ok())
                .ok_or_else(|| invalid("does not fit a ulong"))?;
            field.default_integer = Some(value as i64);
        }
        _ => {
            let value = parse_signed_int(text).map_err(|_| invalid("does not fit a long"))?;
            field.default_integer = Some(value);
        }
    }
    Ok(())
}

/// Parse a float literal including special values (nan, inf, infinity).
fn parse_float(s: &str) -> std::result::Result<f64, ()> {
    let s = s.trim();
    match s {
        "nan" => Ok(f64::NAN),
        "inf" | "infinity" => Ok(f64::INFINITY),
        "-inf" | "-infinity" => Ok(f64::NEG_INFINITY),
        "+inf" | "+infinity" => Ok(f64::INFINITY),
        _ => s.parse::<f64>().map_err(|_| ()),
    }
}

/// Unescape a string literal's contents (between the quotes).
fn unescape_string(s: &str) -> Result<String> {
    // `\x` gives a byte, so that the characters are only known at the end.
    let mut result = Vec::with_capacity(s.len());
    let mut chars = s.chars();

    while let Some(c) = chars.next() {
        if c != '\\' {
            push_char(&mut result, c);
            continue;
        }

        match chars.next() {
            Some('n') => result.push(b'\n'),
            Some('t') => result.push(b'\t'),
            Some('r') => result.push(b'\r'),
            Some('b') => result.push(0x08),
            Some('f') => result.push(0x0c),
            Some(c @ ('\\' | '"' | '\'' | '/')) => push_char(&mut result, c),
            Some(d @ '0'..='7') => {
                // Octal escape: 1-3 octal digits
                let mut octal = String::from(d);
                while octal.len() < 3 {
                    match chars.clone().next() {
                        Some(c @ '0'..='7') => {
                            octal.push(c);
                            chars.next();
                        }
                        _ => break,
                    }
                }
                let code = u32::from_str_radix(&octal, 8)
                    .map_err(|_| ParseError::InvalidEscape(format!("\\{octal}")))?;
                push_code_point(&mut result, code, "\\", &octal)?;
            }
            Some('x') => {
                let (code, _) = hex_escape(&mut chars, 'x', 2)?;
                // Two digits are at most 0xff.
                result.push(code as u8);
            }
            Some('u') => {
                let (code, hex) = hex_escape(&mut chars, 'u', 4)?;
                if !(0xd800..0xdc00).contains(&code) {
                    push_code_point(&mut result, code, "\\u", &hex)?;
                    continue;
                }
                // The first half of a surrogate pair.
                let unpaired = || ParseError::InvalidEscape(format!("\\u{hex} is unpaired"));
                if (chars.next(), chars.next()) != (Some('\\'), Some('u')) {
                    return Err(unpaired());
                }
                let (low, _) = hex_escape(&mut chars, 'u', 4)?;
                if !(0xdc00..0xe000).contains(&low) {
                    return Err(unpaired());
                }
                let code = 0x10000 + ((code & 0x3ff) << 10) + (low & 0x3ff);
                push_code_point(&mut result, code, "\\u", &hex)?;
            }
            Some('U') => {
                let (code, hex) = hex_escape(&mut chars, 'U', 8)?;
                push_code_point(&mut result, code, "\\U", &hex)?;
            }
            Some(other) => {
                return Err(ParseError::InvalidEscape(format!("\\{other}")));
            }
            None => {
                return Err(ParseError::InvalidEscape("trailing backslash".into()));
            }
        }
    }

    String::from_utf8(result).map_err(|_| ParseError::InvalidEscape(format!("no UTF-8 in \"{s}\"")))
}

fn push_char(result: &mut Vec<u8>, c: char) {
    result.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
}

fn push_code_point(result: &mut Vec<u8>, code: u32, prefix: &str, digits: &str) -> Result<()> {
    let c = char::from_u32(code)
        .ok_or_else(|| ParseError::InvalidEscape(format!("{prefix}{digits}")))?;
    push_char(result, c);
    Ok(())
}

/// The number after `\x`, `\u` or `\U`, and its text.
fn hex_escape(chars: &mut std::str::Chars<'_>, kind: char, digits: usize) -> Result<(u32, String)> {
    let hex: String = chars.by_ref().take(digits).collect();
    if hex.len() != digits || !hex.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return Err(ParseError::InvalidEscape(format!("\\{kind}{hex}")));
    }
    let code = u32::from_str_radix(&hex, 16)
        .map_err(|_| ParseError::InvalidEscape(format!("\\{kind}{hex}")))?;
    Ok((code, hex))
}

// ---------------------------------------------------------------------------
// Unit tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_int_literal_decimal() {
        assert_eq!(parse_int_literal("42").unwrap(), 42);
        assert_eq!(parse_int_literal("0").unwrap(), 0);
        assert_eq!(parse_int_literal("123456").unwrap(), 123456);
    }

    #[test]
    fn test_parse_int_literal_hex() {
        assert_eq!(parse_int_literal("0xFF").unwrap(), 255);
        assert_eq!(parse_int_literal("0XFF").unwrap(), 255);
        assert_eq!(parse_int_literal("0xF").unwrap(), 15);
        assert_eq!(parse_int_literal("0x0").unwrap(), 0);
    }

    #[test]
    fn test_parse_signed_int() {
        assert_eq!(parse_signed_int("42"), Ok(42));
        assert_eq!(parse_signed_int("-1"), Ok(-1));
        assert_eq!(parse_signed_int("+5"), Ok(5));
        assert_eq!(parse_signed_int("-0xFF"), Ok(-255));
        assert!(parse_signed_int("abc").is_err());
    }

    #[test]
    #[allow(clippy::approx_constant)]
    fn test_parse_float() {
        assert_eq!(parse_float("3.14"), Ok(3.14_f64));
        assert_eq!(parse_float("1e10"), Ok(1e10));
        assert!(parse_float("nan").unwrap().is_nan());
        assert_eq!(parse_float("inf"), Ok(f64::INFINITY));
        assert_eq!(parse_float("-inf"), Ok(f64::NEG_INFINITY));
        assert_eq!(parse_float("infinity"), Ok(f64::INFINITY));
        assert_eq!(parse_float("+inf"), Ok(f64::INFINITY));
    }

    #[test]
    fn test_unescape_string_basic() {
        assert_eq!(unescape_string("hello").unwrap(), "hello");
        assert_eq!(unescape_string("").unwrap(), "");
    }

    #[test]
    fn test_unescape_string_escapes() {
        assert_eq!(unescape_string("a\\nb").unwrap(), "a\nb");
        assert_eq!(unescape_string("a\\tb").unwrap(), "a\tb");
        assert_eq!(unescape_string("a\\rb").unwrap(), "a\rb");
        assert_eq!(unescape_string("a\\\\b").unwrap(), "a\\b");
        assert_eq!(unescape_string("a\\\"b").unwrap(), "a\"b");
        assert_eq!(unescape_string("a\\0b").unwrap(), "a\0b");
    }

    #[test]
    fn every_escape_of_upstream_is_known() {
        // Arrange
        let text = r#"\b\f\'\/\xC3\xA9\u00e9\ud83d\ude00"#;

        // Act
        let result = unescape_string(text);

        // Assert
        assert_eq!(result.unwrap(), "\u{8}\u{c}'/\u{e9}\u{e9}\u{1f600}");
    }

    #[test]
    fn halves_of_characters_are_an_error() {
        // Arrange
        let texts = [
            r"\ud83d",
            r"\ud83dx",
            r"\ud83d\n",
            r"\ud83d\ud83d",
            r"\ude00",
            r"\xC3",
            r"\x4",
            r"\u12",
        ];

        for text in texts {
            // Act
            let result = unescape_string(text);

            // Assert
            assert!(result.is_err(), "{text}");
        }
    }

    #[test]
    fn quotes_can_be_escaped_in_either_kind_of_string() {
        // Arrange
        let source = r#"table T { a:string = 'it\'s "a"'; b:string = "it's \"a\""; }"#;

        // Act
        let output = FbsParser::new(source).parse();

        // Assert
        let schema = output.unwrap().schema;
        let defaults: Vec<_> = schema.objects[0]
            .fields
            .iter()
            .map(|field| field.default_string.as_deref())
            .collect();
        assert_eq!(defaults, [Some("it's \"a\""), Some("it's \"a\"")]);
    }

    #[test]
    fn test_unescape_string_hex() {
        assert_eq!(unescape_string("\\x41").unwrap(), "A");
        assert_eq!(unescape_string("\\x61").unwrap(), "a");
    }

    #[test]
    fn test_unescape_string_unicode() {
        assert_eq!(unescape_string("\\u0041").unwrap(), "A");
        assert_eq!(unescape_string("\\U00000041").unwrap(), "A");
    }

    #[test]
    fn test_unescape_string_octal() {
        assert_eq!(unescape_string("\\0").unwrap(), "\0");
        assert_eq!(unescape_string("\\101").unwrap(), "A");
        assert_eq!(unescape_string("\\077").unwrap(), "?");
        assert_eq!(unescape_string("\\0x").unwrap(), "\0x");
    }

    #[test]
    fn test_unescape_string_invalid() {
        assert!(unescape_string("\\q").is_err());
    }
}
