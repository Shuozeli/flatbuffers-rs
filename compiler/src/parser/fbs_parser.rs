//! The syntax of schemas, as upstream's `idl_parser.cpp` reads it (Apache-2.0).
//! What the names in it stand for is up to the analyzer.

use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::{Duration, Instant};
#[cfg(target_arch = "wasm32")]
use web_time::{Duration, Instant};

use crate::idl_lexer::{LexError, Lexer, Token};
use crate::idl_number::integer_of;
use crate::parser::base_type::{base_type_size, lookup_base_type};
use crate::parser::error::{ParseError, Result};
use crate::schema::{self as schema, BaseType, DefaultKind, DefaultValue};

/// Maximum input size in bytes (10 MB).
const MAX_INPUT_SIZE: usize = 10 * 1024 * 1024;

/// Maximum time allowed for parsing (10 seconds).
const PARSE_TIMEOUT: Duration = Duration::from_secs(10);

/// How deep types and function calls may be nested, as in upstream.
const MAX_DEPTH: usize = 64;

// ---------------------------------------------------------------------------
// Parser output: parsed schema + side-channel state
// ---------------------------------------------------------------------------

/// A declaration whose meaning depends on those in front of it. The numbers are
/// positions in the lists of the [`schema::Schema`].
#[derive(Debug, Clone, PartialEq)]
pub enum Declaration {
    Attribute(String),
    Object(usize),
    Enum(usize),
    Service(usize),
    RootType(RootType),
    /// The end of an included file. The root type of such a file does not count.
    EndOfInclude,
}

/// A `root_type` statement.
#[derive(Debug, Clone, PartialEq)]
pub struct RootType {
    pub name: String,
    /// The namespace that was active.
    pub namespace: Option<String>,
    pub span: schema::Span,
}

/// State accumulated during parsing that is not part of the Schema
/// itself but is needed by downstream passes (semantic analysis).
#[derive(Debug, Default, Clone)]
pub struct ParserState {
    /// In the order of the source.
    pub declarations: Vec<Declaration>,
    /// The `native_include` statements, in order.
    pub native_includes: Vec<String>,
    /// The namespace that was active at the end of the file.
    pub last_namespace: Option<schema::Namespace>,
    /// The `namespace` statements, except for `namespace;`.
    pub namespaces: Vec<String>,
    /// The number of `include` statements before each `native_include`.
    pub includes_before_native: Vec<usize>,
    /// Where the JSON object starts that follows the declarations.
    pub json_start: Option<usize>,
}

/// Result of parsing a single `.fbs` file.
pub struct ParseOutput {
    pub schema: schema::Schema,
    pub state: ParserState,
}

impl From<LexError> for ParseError {
    fn from(error: LexError) -> Self {
        Self::SyntaxError {
            line: error.line,
            column: error.column,
            context: error.message,
        }
    }
}

/// The start of a declaration, field or value.
struct Start {
    span: schema::Span,
    documentation: Option<schema::Documentation>,
}

// ---------------------------------------------------------------------------
// FbsParser
// ---------------------------------------------------------------------------

pub struct FbsParser<'src> {
    source: &'src [u8],
    file_name: Option<Arc<str>>,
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
    pub fn parse_until_error(self) -> (ParseOutput, Option<ParseError>) {
        let mut output = ParseOutput {
            schema: schema::Schema::default(),
            state: ParserState::default(),
        };
        let result = self.parse_into(&mut output);
        (output, result.err())
    }

    fn parse_into(self, output: &mut ParseOutput) -> Result<()> {
        if self.source.len() > MAX_INPUT_SIZE {
            return Err(ParseError::InputTooLarge {
                size: self.source.len(),
                max: MAX_INPUT_SIZE,
            });
        }
        let mut reader = Reader {
            lexer: Lexer::new(self.source, false)?,
            file_name: self.file_name,
            namespace: None,
            deadline: Instant::now() + PARSE_TIMEOUT,
            schema: &mut output.schema,
            state: &mut output.state,
        };
        let result = reader.declarations();
        reader.state.last_namespace = reader.namespace;
        result
    }
}

struct Reader<'src, 'out> {
    lexer: Lexer<'src>,
    file_name: Option<Arc<str>>,
    namespace: Option<schema::Namespace>,
    deadline: Instant,
    schema: &'out mut schema::Schema,
    state: &'out mut ParserState,
}

impl Reader<'_, '_> {
    fn declarations(&mut self) -> Result<()> {
        // Only in front of everything else.
        loop {
            if self.lexer.is_identifier("include") {
                self.include()?;
            } else if self.lexer.is_identifier("native_include") {
                self.native_include()?;
            } else {
                break;
            }
        }
        while self.lexer.token != Token::Eof {
            self.check_timeout()?;
            if self.lexer.is(b'{') {
                self.state.json_start = Some(self.lexer.start);
                break;
            }
            let keyword = match self.lexer.token {
                Token::Identifier => self.lexer.text(),
                _ => String::new(),
            };
            match keyword.as_str() {
                "namespace" => self.namespace()?,
                "table" | "struct" => self.object(keyword == "struct")?,
                "enum" => self.enumeration(false)?,
                "union" => self.enumeration(true)?,
                "root_type" => self.root_type()?,
                "file_extension" => {
                    self.lexer.next()?;
                    self.schema.file_ext = Some(self.string()?);
                    self.symbol(b';')?;
                }
                "file_identifier" => self.file_identifier()?,
                "attribute" => self.attribute()?,
                "rpc_service" => self.service()?,
                "include" => return Err(self.error("includes must come before declarations")),
                _ => return Err(self.error("declaration expected")),
            }
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Tokens
    // -----------------------------------------------------------------------

    /// Check whether the parsing deadline has elapsed.
    fn check_timeout(&self) -> Result<()> {
        if Instant::now() > self.deadline {
            return Err(ParseError::ParseTimeout);
        }
        Ok(())
    }

    /// An error at the current token.
    fn error(&self, message: impl std::fmt::Display) -> ParseError {
        self.lexer.fail(message).into()
    }

    /// An error at a saved `(line, column)` position.
    fn error_at(&self, position: (usize, usize), message: impl std::fmt::Display) -> ParseError {
        ParseError::SyntaxError {
            line: position.0,
            column: position.1,
            context: message.to_string(),
        }
    }

    fn position(&self) -> (usize, usize) {
        (self.lexer.line, self.lexer.column())
    }

    fn symbol(&mut self, symbol: u8) -> Result<()> {
        Ok(self.lexer.expect_symbol(symbol)?)
    }

    /// Skip `symbol` if it is next.
    fn skip(&mut self, symbol: u8) -> Result<bool> {
        let is_next = self.lexer.is(symbol);
        if is_next {
            self.lexer.next()?;
        }
        Ok(is_next)
    }

    /// Read an identifier, which may be a keyword.
    fn identifier(&mut self) -> Result<String> {
        let name = self.lexer.text();
        self.lexer.expect(Token::Identifier)?;
        Ok(name)
    }

    /// Read a name such as `Foo.Bar.Baz`.
    fn full_identifier(&mut self) -> Result<String> {
        let mut name = self.identifier()?;
        while self.skip(b'.')? {
            name.push('.');
            name.push_str(&self.identifier()?);
        }
        Ok(name)
    }

    fn string(&mut self) -> Result<String> {
        let text = self.lexer.text();
        self.lexer.expect(Token::String)?;
        Ok(text)
    }

    /// Where the current token is.
    fn span(&self) -> schema::Span {
        self.span_at(self.lexer.line, self.lexer.column())
    }

    fn span_at(&self, line: usize, column: usize) -> schema::Span {
        let position = |number: usize| u32::try_from(number).unwrap_or(u32::MAX);
        schema::Span::new(self.file_name.clone(), position(line), position(column))
    }

    /// The comments in front of the current token, and where they start.
    /// Comments in other places are ignored, as upstream does.
    fn start(&self) -> Start {
        let lines = self.lexer.doc_comment.iter();
        let lines: Vec<_> = lines
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect();
        match self.lexer.doc_position {
            Some((line, column)) => Start {
                span: self.span_at(line, column),
                documentation: Some(schema::Documentation { lines }),
            },
            None => Start {
                span: self.span(),
                documentation: None,
            },
        }
    }

    // -----------------------------------------------------------------------
    // Statements
    // -----------------------------------------------------------------------

    fn include(&mut self) -> Result<()> {
        self.lexer.next()?;
        let filename = self.string()?;
        self.symbol(b';')?;
        self.schema.fbs_files.push(schema::SchemaFile {
            filename: Some(filename),
            ..Default::default()
        });
        Ok(())
    }

    fn native_include(&mut self) -> Result<()> {
        self.lexer.next()?;
        let name = self.string()?;
        self.state.native_includes.push(name);
        let includes = self.schema.fbs_files.len();
        self.state.includes_before_native.push(includes);
        self.symbol(b';')
    }

    fn namespace(&mut self) -> Result<()> {
        self.lexer.next()?;
        // `namespace;` goes back to the root namespace.
        let name = if self.lexer.is(b';') {
            None
        } else {
            Some(self.full_identifier()?)
        };
        self.state.namespaces.extend(name.clone());
        self.namespace = name.map(|name| schema::Namespace {
            namespace: Some(name),
        });
        self.symbol(b';')
    }

    fn root_type(&mut self) -> Result<()> {
        let span = self.span();
        self.lexer.next()?;
        let name = self.full_identifier()?;
        let namespace = self.namespace.as_ref();
        let root_type = RootType {
            name,
            namespace: namespace.and_then(|namespace| namespace.namespace.clone()),
            span,
        };
        let declaration = Declaration::RootType(root_type);
        self.state.declarations.push(declaration);
        self.symbol(b';')
    }

    fn file_identifier(&mut self) -> Result<()> {
        self.lexer.next()?;
        let identifier = self.string()?;
        if identifier.len() != 4 {
            return Err(self.error("file_identifier must be exactly 4 characters"));
        }
        self.schema.file_ident = Some(identifier);
        self.symbol(b';')
    }

    fn attribute(&mut self) -> Result<()> {
        self.lexer.next()?;
        let name = if self.lexer.token == Token::Identifier {
            self.identifier()?
        } else {
            self.string()?
        };
        self.symbol(b';')?;
        self.state.declarations.push(Declaration::Attribute(name));
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Tables and structs
    // -----------------------------------------------------------------------

    fn object(&mut self, is_struct: bool) -> Result<()> {
        let start = self.start();
        self.lexer.next()?;
        let name_pos = self.position();
        let name = self.identifier()?;
        let (attributes, fields) = match self.object_body() {
            Ok(body) => body,
            // Like upstream's `StartStruct`, a repeated name fails before its body is read.
            Err(ParseError::SyntaxError { .. }) if !self.lexer.failed && self.has_object(&name) => {
                return Err(self.error_at(
                    name_pos,
                    format!("datatype already exists: {}", self.qualified(&name)),
                ));
            }
            Err(error) => return Err(error),
        };

        let declaration = Declaration::Object(self.schema.objects.len());
        self.state.declarations.push(declaration);
        self.schema.objects.push(schema::Object {
            name: Some(name),
            fields,
            is_struct,
            attributes,
            documentation: start.documentation,
            namespace: self.namespace.clone(),
            span: Some(start.span),
            ..Default::default()
        });
        Ok(())
    }

    fn object_body(&mut self) -> Result<(Option<schema::Attributes>, Vec<schema::Field>)> {
        let attributes = self.metadata()?;
        self.symbol(b'{')?;
        let mut fields = Vec::new();
        while !self.lexer.is(b'}') {
            self.check_timeout()?;
            fields.push(self.field()?);
        }
        self.symbol(b'}')?;
        Ok((attributes, fields))
    }

    fn field(&mut self) -> Result<schema::Field> {
        let start = self.start();
        let name = self.identifier()?;
        self.symbol(b':')?;
        let type_ = self.type_()?;
        let unresolved_default = if self.skip(b'=')? {
            Some(self.default_value()?)
        } else {
            None
        };
        let attributes = self.metadata()?;
        self.symbol(b';')?;
        Ok(schema::Field {
            name: Some(name),
            type_: Some(type_),
            unresolved_default,
            attributes,
            documentation: start.documentation,
            span: Some(start.span),
            ..Default::default()
        })
    }

    fn type_(&mut self) -> Result<schema::Type> {
        let span = Some(self.span());
        if !self.lexer.is(b'[') {
            return self.single_type(span);
        }
        // A vector: `[type]`, or an array: `[type:length]`.
        self.lexer.next()?;
        if self.lexer.is(b'[') {
            return Err(self.error("nested vector types not supported (wrap in table first)"));
        }
        let element = self.single_type(None)?;
        let fixed_length = if self.skip(b':')? {
            Some(self.array_length()?)
        } else {
            None
        };
        self.symbol(b']')?;
        Ok(schema::Type {
            base_type: Some(match fixed_length {
                Some(_) => BaseType::BASE_TYPE_ARRAY,
                None => BaseType::BASE_TYPE_VECTOR,
            }),
            base_size: Some(4),
            element_type: element.base_type,
            element_size: element.base_size,
            unresolved_name: element.unresolved_name,
            fixed_length,
            span,
            ..Default::default()
        })
    }

    fn array_length(&mut self) -> Result<u32> {
        if self.lexer.token != Token::Integer {
            return Err(self.error("length of fixed-length array must be an integer value"));
        }
        let length = integer_of(&self.lexer.text(), BaseType::BASE_TYPE_U_SHORT)
            .ok()
            .and_then(|length| u32::try_from(length).ok())
            .filter(|length| *length > 0)
            .ok_or_else(|| {
                self.error("length of fixed-length array must be positive and fit to uint16_t type")
            })?;
        self.lexer.next()?;
        Ok(length)
    }

    /// A builtin type, or the name of another one.
    fn single_type(&mut self, span: Option<schema::Span>) -> Result<schema::Type> {
        if self.lexer.token != Token::Identifier {
            return Err(self.error("illegal type syntax"));
        }
        if let Some(base_type) = lookup_base_type(&self.lexer.text()) {
            self.lexer.next()?;
            return Ok(schema::Type {
                base_type: Some(base_type),
                base_size: base_type_size(base_type),
                span,
                ..Default::default()
            });
        }
        Ok(named_type(self.full_identifier()?, span))
    }

    /// The default of a field. Whether it suits the type is not known yet.
    fn default_value(&mut self) -> Result<DefaultValue> {
        let mut functions = Vec::new();
        loop {
            let mut sign = "";
            if let Token::Symbol(symbol @ (b'+' | b'-')) = self.lexer.token {
                self.lexer.next()?;
                if self.lexer.token != Token::Identifier {
                    return Err(self.error("constant name expected"));
                }
                sign = if symbol == b'-' { "-" } else { "+" };
            }
            let text = [sign, &self.lexer.borrowed_text()].concat();
            let kind = match self.lexer.token {
                Token::Identifier if self.lexer.is_call() => {
                    functions.push(text);
                    if functions.len() > MAX_DEPTH {
                        return Err(
                            self.error(format!("maximum parsing depth {MAX_DEPTH} reached"))
                        );
                    }
                    self.lexer.next()?;
                    self.symbol(b'(')?;
                    continue;
                }
                Token::Identifier => DefaultKind::Identifier,
                Token::String if self.lexer.is_plain_string() => DefaultKind::PlainString,
                Token::String => DefaultKind::String,
                Token::Integer => DefaultKind::Integer,
                Token::Float => DefaultKind::Float,
                Token::Symbol(b'[') => {
                    self.lexer.next()?;
                    if !self.lexer.is(b']') {
                        return Err(self.error("Expected `]` in vector default"));
                    }
                    DefaultKind::EmptyVector
                }
                Token::Symbol(_) | Token::Eof => {
                    return Err(self.error(format!(
                        "Cannot assign token starting with '{}'",
                        self.lexer.describe()
                    )))
                }
            };
            self.lexer.next()?;
            for _ in &functions {
                self.symbol(b')')?;
            }
            return Ok(DefaultValue {
                kind,
                text,
                functions,
            });
        }
    }

    // -----------------------------------------------------------------------
    // Enums and unions
    // -----------------------------------------------------------------------

    fn enumeration(&mut self, is_union: bool) -> Result<()> {
        let start = self.start();
        self.lexer.next()?;
        let name_pos = self.position();
        let name = self.identifier()?;
        let (underlying_type, attributes, values) = match self.enum_body(is_union) {
            Ok(body) => body,
            // Like upstream's `StartEnum`, a repeated name fails before its type or body is read.
            Err(ParseError::SyntaxError { .. }) if !self.lexer.failed && self.has_enum(&name) => {
                return Err(self.error_at(
                    name_pos,
                    format!("enum already exists: {}", self.qualified(&name)),
                ));
            }
            Err(error) => return Err(error),
        };

        let declaration = Declaration::Enum(self.schema.enums.len());
        self.state.declarations.push(declaration);
        self.schema.enums.push(schema::Enum {
            name: Some(name),
            values,
            is_union,
            underlying_type: Some(underlying_type),
            attributes,
            documentation: start.documentation,
            namespace: self.namespace.clone(),
            span: Some(start.span),
            ..Default::default()
        });
        Ok(())
    }

    fn enum_body(
        &mut self,
        is_union: bool,
    ) -> Result<(
        schema::Type,
        Option<schema::Attributes>,
        Vec<schema::EnumVal>,
    )> {
        let type_pos = self.position();
        let underlying_type = if self.skip(b':')? {
            self.type_()?
        } else if is_union {
            schema::Type {
                base_type: Some(BaseType::BASE_TYPE_U_TYPE),
                ..Default::default()
            }
        } else {
            return Err(self.error(
                "must specify the underlying integer type for this enum (e.g. ': short', which \
                 was the default).",
            ));
        };
        let attributes = self.metadata()?;
        self.symbol(b'{')?;
        let mut values = Vec::new();
        // Like upstream, an enum always has a value.
        if is_union || self.lexer.is(b'}') {
            values.push(schema::EnumVal {
                name: Some("NONE".to_string()),
                ..Default::default()
            });
        }
        while !self.lexer.is(b'}') {
            self.check_timeout()?;
            match self.enum_value(is_union) {
                Ok(value) => values.push(value),
                // Like upstream's `ParseEnum`, a bad underlying type fails before the values.
                Err(ParseError::SyntaxError { .. })
                    if !self.lexer.failed && self.is_non_integral_type(&underlying_type) =>
                {
                    let kind = if is_union { "union" } else { "enum" };
                    return Err(
                        self.error_at(type_pos, format!("underlying {kind} type must be integral"))
                    );
                }
                Err(error) => return Err(error),
            }
            if !self.skip(b',')? {
                break;
            }
        }
        self.symbol(b'}')?;
        Ok((underlying_type, attributes, values))
    }

    fn is_non_integral_type(&self, ty: &schema::Type) -> bool {
        if let Some(name) = ty.unresolved_name.as_deref() {
            if !self.schema.fbs_files.is_empty() {
                return false;
            }
            let short = name.rsplit('.').next().unwrap_or(name);
            return !self
                .schema
                .enums
                .iter()
                .any(|enum_def| enum_def.name.as_deref() == Some(short));
        }
        let base_type = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
        !base_type.is_scalar()
            || matches!(
                base_type,
                BaseType::BASE_TYPE_BOOL | BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE
            )
    }

    fn qualified(&self, name: &str) -> String {
        match self
            .namespace
            .as_ref()
            .and_then(|ns| ns.namespace.as_deref())
        {
            Some(ns) if !ns.is_empty() => format!("{ns}.{name}"),
            _ => name.to_string(),
        }
    }

    fn has_object(&self, name: &str) -> bool {
        let current = self
            .namespace
            .as_ref()
            .and_then(|ns| ns.namespace.as_deref());
        self.schema.objects.iter().any(|object| {
            object
                .namespace
                .as_ref()
                .and_then(|ns| ns.namespace.as_deref())
                == current
                && object.name.as_deref() == Some(name)
        })
    }

    fn has_enum(&self, name: &str) -> bool {
        let current = self
            .namespace
            .as_ref()
            .and_then(|ns| ns.namespace.as_deref());
        self.schema.enums.iter().any(|enum_def| {
            enum_def
                .namespace
                .as_ref()
                .and_then(|ns| ns.namespace.as_deref())
                == current
                && enum_def.name.as_deref() == Some(name)
        })
    }

    fn enum_value(&mut self, is_union: bool) -> Result<schema::EnumVal> {
        let start = self.start();
        let (name, union_type) = if is_union {
            let name = self.full_identifier()?;
            let union_type = if self.skip(b':')? {
                self.type_()?
            } else {
                named_type(name.clone(), None)
            };
            (name, Some(union_type))
        } else {
            (self.identifier()?, None)
        };
        let unresolved_value = if self.skip(b'=')? {
            let text = self.lexer.text();
            self.lexer.expect(Token::Integer)?;
            Some(text)
        } else {
            None
        };
        Ok(schema::EnumVal {
            name: Some(name),
            unresolved_value,
            union_type,
            attributes: self.metadata()?,
            documentation: start.documentation,
            span: Some(start.span),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------------
    // RPC service
    // -----------------------------------------------------------------------

    fn service(&mut self) -> Result<()> {
        let start = self.start();
        self.lexer.next()?;
        let name = self.identifier()?;
        let attributes = self.metadata()?;
        self.symbol(b'{')?;
        // There has to be at least one method.
        let mut calls = vec![self.rpc_method()?];
        while !self.lexer.is(b'}') {
            self.check_timeout()?;
            calls.push(self.rpc_method()?);
        }
        self.symbol(b'}')?;

        let declaration = Declaration::Service(self.schema.services.len());
        self.state.declarations.push(declaration);
        self.schema.services.push(schema::Service {
            name: Some(name),
            calls,
            attributes,
            documentation: start.documentation,
            namespace: self.namespace.clone(),
            span: Some(start.span),
            ..Default::default()
        });
        Ok(())
    }

    fn rpc_method(&mut self) -> Result<schema::RpcCall> {
        let start = self.start();
        let name = self.identifier()?;
        self.symbol(b'(')?;
        let request = self.full_identifier()?;
        self.symbol(b')')?;
        self.symbol(b':')?;
        let response = self.full_identifier()?;
        let attributes = self.metadata()?;
        self.symbol(b';')?;
        let table = |name| schema::Object {
            name: Some(name),
            ..Default::default()
        };
        Ok(schema::RpcCall {
            name: Some(name),
            request: Some(table(request)),
            response: Some(table(response)),
            attributes,
            documentation: start.documentation,
            span: Some(start.span),
            ..Default::default()
        })
    }

    // -----------------------------------------------------------------------
    // Metadata (attributes in parentheses)
    // -----------------------------------------------------------------------

    fn metadata(&mut self) -> Result<Option<schema::Attributes>> {
        if !self.skip(b'(')? {
            return Ok(None);
        }
        let mut attributes = schema::Attributes::default();
        loop {
            self.check_timeout()?;
            if !matches!(self.lexer.token, Token::Identifier | Token::String) {
                return Err(self.error(format!(
                    "attribute name must be either identifier or string: {}",
                    self.lexer.borrowed_text()
                )));
            }
            let key = self.lexer.text();
            self.lexer.next()?;
            let value = if self.skip(b':')? {
                Some(self.attribute_value()?)
            } else {
                None
            };
            attributes.entries.push(schema::KeyValue {
                key: Some(key),
                value,
            });
            if self.skip(b')')? {
                return Ok(Some(attributes));
            }
            self.symbol(b',')?;
        }
    }

    /// Parse the value of an attribute. A string keeps its quotes, but not its
    /// escapes; see [`schema::unquoted`].
    fn attribute_value(&mut self) -> Result<String> {
        let value = match self.lexer.token {
            Token::String => format!("\"{}\"", self.lexer.borrowed_text()),
            // Like upstream, `0x10` is written as `16`, and `007` as `7`.
            Token::Integer => integer_of(&self.lexer.borrowed_text(), BaseType::BASE_TYPE_INT)
                .map_err(|message| self.error(message))?
                .to_string(),
            Token::Float | Token::Identifier | Token::Symbol(_) | Token::Eof => {
                return Err(self.error(format!(
                    "Cannot assign token starting with '{}' to value of <> type.",
                    self.lexer.describe()
                )))
            }
        };
        self.lexer.next()?;
        Ok(value)
    }
}

/// The type called `name`, which counts as a table until it is resolved.
fn named_type(name: String, span: Option<schema::Span>) -> schema::Type {
    schema::Type {
        base_type: Some(BaseType::BASE_TYPE_TABLE),
        base_size: Some(4),
        unresolved_name: Some(name),
        span,
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn error(source: &str) -> String {
        let result = FbsParser::new(source).parse();
        result.err().map_or_else(String::new, |e| e.to_string())
    }

    #[test]
    fn malformed_declarations_are_errors() {
        // Arrange
        let cases = [
            ("", "input file is empty"),
            ("// nothing", "input file is empty"),
            (
                "table T { a:int; } include \"b.fbs\";",
                "includes must come",
            ),
            (
                "attribute a; native_include \"b.h\";",
                "declaration expected",
            ),
            ("table T { a:int (); }", "attribute name must be"),
            ("table T { a:int (id:0,); }", "attribute name must be"),
            (
                "table T { a:int (id:x); }",
                "Cannot assign token starting with 'x'",
            ),
            ("table T { a:int (id:1.5); }", "Cannot assign token"),
            ("table T { a:int (id:2147483648); }", "does not fit"),
            ("table T { a:[[int]]; }", "nested vector types"),
            ("struct T { a:[int:0]; }", "must be positive"),
            ("struct T { a:[int:65536]; }", "must be positive"),
            ("struct T { a:[int:N]; }", "must be an integer value"),
            (
                "table T { a:int = {}; }",
                "Cannot assign token starting with '{'",
            ),
            ("table T { a:[int] = [1]; }", "Expected `]`"),
            ("table T { a:int = - 1; }", "invalid number"),
            (
                "table T { a:int; /// late\n b:int; }",
                "on a line on its own",
            ),
            ("enum E { A }", "must specify the underlying integer type"),
            (
                "enum X:byte { Y } enum X {",
                "line 1, column 24: enum already exists: X",
            ),
            (
                "enum X:bool { Y = true }",
                "underlying enum type must be integral",
            ),
            (
                "struct MyStruct { x:int; } enum E:MyStruct { A = 1.5 }",
                "underlying enum type must be integral",
            ),
            (
                "enum E:Unknown { A = 1.5 }",
                "underlying enum type must be integral",
            ),
            (
                "table X { Y:int; } table X {",
                "line 1, column 26: datatype already exists: X",
            ),
            (
                "table X { Y:int; } table X { /* unclosed",
                "end of file in comment",
            ),
            ("enum E:byte { A = B }", "expecting: integer constant"),
            ("rpc_service S { }", "expecting: identifier"),
            ("file_identifier \"ABC\";", "must be exactly 4"),
            ("namespace a.;", "expecting: identifier"),
            ("table T { a:string = \"\\0\"; }", "unknown escape code"),
        ];

        for (source, expected) in cases {
            // Act
            let error = error(source);

            // Assert
            assert!(error.contains(expected), "{source}: {error}");
        }
    }

    #[test]
    fn calls_can_only_be_nested_so_deep() {
        // Arrange
        let nested = |depth| {
            let (open, close) = ("sin(".repeat(depth), ")".repeat(depth));
            format!("table T {{ a:float = {open}1{close}; }}")
        };

        // Act
        let errors = [error(&nested(MAX_DEPTH)), error(&nested(MAX_DEPTH + 1))];

        // Assert
        assert_eq!(errors[0], "");
        assert!(errors[1].contains("maximum parsing depth"), "{}", errors[1]);
    }

    #[test]
    fn quotes_can_be_escaped_in_either_kind_of_string() {
        // Arrange
        let source = r#"table T { a:string = 'it\'s "a"'; b:string = "it's \"a\""; }"#;

        // Act
        let output = FbsParser::new(source).parse();

        // Assert
        let schema = output.unwrap().schema;
        let fields = schema.objects[0].fields.iter();
        let defaults = fields.filter_map(|field| field.unresolved_default.as_ref());
        let texts: Vec<_> = defaults.map(|default| default.text.as_str()).collect();
        assert_eq!(texts, ["it's \"a\"", "it's \"a\""]);
    }

    #[test]
    fn json_can_follow_the_declarations() {
        // Arrange
        let source = "table A { x:int; } root_type A; { x: 1 }";

        // Act
        let output = FbsParser::new(source).parse().unwrap();

        // Assert
        assert_eq!(output.state.json_start, Some(32));
        assert_eq!(output.schema.objects.len(), 1);
    }
}
