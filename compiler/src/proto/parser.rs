//! Reads `.proto` files into [`Declarations`]. A port of the `ParseProto*`
//! functions of upstream's `idl_parser.cpp` (Apache-2.0).

use std::fs;
use std::path::{Path, PathBuf};

use super::model::{
    BaseType, Declarations, EnumId, EnumValue, Enumeration, Field, Namespace, NamespaceId, Table,
    TableId, Type,
};
use super::{ProtoError, ProtoOptions};
use crate::idl_lexer::{Lexer, Token};

/// Upstream has no limit and overflows its stack.
const MAX_NESTING: usize = 64;

const GLOBAL_NAMESPACE: NamespaceId = 0;

/// Parse the file and all its imports, and check that all types are declared.
pub(super) fn parse(path: &Path, options: &ProtoOptions) -> Result<Declarations, ProtoError> {
    parse_source(path, read(path)?, options)
}

/// Like [`parse`], with the content of the file.
pub(super) fn parse_source(
    path: &Path,
    source: Vec<u8>,
    options: &ProtoOptions,
) -> Result<Declarations, ProtoError> {
    let mut state = State {
        options,
        declarations: Declarations {
            namespaces: vec![Namespace::default()],
            ..Default::default()
        },
        anonymous_tables: 0,
        current_namespace: GLOBAL_NAMESPACE,
    };
    parse_file(&mut state, path, source, "", 0)?;
    state
        .resolve_enums_used_early()
        .map_err(|message| syntax_error(path, message))?;
    Ok(state.declarations)
}

fn read(path: &Path) -> Result<Vec<u8>, ProtoError> {
    let source = fs::read(path).map_err(|source| ProtoError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    // Upstream refuses a zero byte only in the main file.
    if source.contains(&0) || std::str::from_utf8(&source).is_err() {
        return Err(ProtoError::NotText {
            path: path.to_path_buf(),
        });
    }
    Ok(source)
}

fn syntax_error(path: &Path, message: String) -> ProtoError {
    ProtoError::Syntax {
        path: path.to_path_buf(),
        message,
    }
}

/// What is shared by a file and its imports.
struct State<'a> {
    options: &'a ProtoOptions,
    declarations: Declarations,
    anonymous_tables: usize,
    current_namespace: NamespaceId,
}

/// Parse one file. Its imports come first, wherever they are used from.
fn parse_file(
    state: &mut State<'_>,
    path: &Path,
    source: Vec<u8>,
    import_name: &str,
    depth: usize,
) -> Result<(), ProtoError> {
    if depth > MAX_NESTING {
        return Err(syntax_error(path, "imports are nested too deep".into()));
    }
    let hash = file_hash(path, &source);
    if state.declarations.files.contains_key(&hash) {
        return Ok(());
    }
    // After every import, upstream starts again at the top of this file.
    loop {
        state.declarations.files.insert(hash, import_name.into());
        state.current_namespace = GLOBAL_NAMESPACE;
        let mut parser =
            FileParser::new(state, path, &source).map_err(|error| syntax_error(path, error))?;
        let import = parser
            .find_next_import()
            .map_err(|error| syntax_error(path, error))?;
        let Some(name) = import else {
            return parser
                .parse_declarations()
                .map_err(|error| syntax_error(path, error));
        };
        let imported = locate_import(path, &name, &state.options.include_paths);
        let content = read(&imported)?;
        parse_file(state, &imported, content, &name, depth + 1)?;
        state.mark_as_imported();
        state.declarations.files.remove(&hash);
    }
}

/// Next to the importing file, or else in an include path.
fn locate_import(path: &Path, name: &str, include_paths: &[PathBuf]) -> PathBuf {
    let local = path.parent().unwrap_or(Path::new("")).join(name);
    let candidates = include_paths.iter().map(|directory| directory.join(name));
    std::iter::once(local.clone())
        .chain(candidates)
        .find(|candidate| candidate.exists())
        .unwrap_or(local)
}

/// Upstream's `HashFile`.
fn file_hash(path: &Path, source: &[u8]) -> u64 {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let content = if source.is_empty() { 0 } else { fnv1a(source) };
    fnv1a(name.as_bytes()) ^ content
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2645, |hash, &byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

type Parsed<T> = Result<T, String>;

impl State<'_> {
    fn mark_as_imported(&mut self) {
        let declarations = &mut self.declarations;
        for table in &mut declarations.tables {
            table.is_imported = true;
        }
        for enumeration in &mut declarations.enums {
            enumeration.is_imported = true;
        }
    }

    fn namespace(&self) -> &Namespace {
        &self.declarations.namespaces[self.current_namespace]
    }

    /// The namespace with these components, which is added if it is new.
    fn enter_namespace(&mut self, namespace: Namespace) {
        let namespaces = &mut self.declarations.namespaces;
        let known = namespaces
            .iter()
            .position(|other| other.components == namespace.components);
        self.current_namespace = known.unwrap_or_else(|| {
            namespaces.push(namespace);
            namespaces.len() - 1
        });
    }

    /// Look for `name` in the current namespace and its parents.
    fn lookup<T: Copy>(
        &self,
        name: &str,
        skip: usize,
        find: impl Fn(&Declarations, &str) -> Option<T>,
    ) -> Option<T> {
        let namespace = self.namespace();
        let count = namespace.components.len().checked_sub(skip)?;
        (0..=count)
            .rev()
            .find_map(|count| find(&self.declarations, &namespace.qualify_with(name, count)))
    }

    fn lookup_enum(&self, name: &str) -> Option<EnumId> {
        self.lookup(name, 0, |declarations, name| {
            declarations.enum_names.get(name).copied()
        })
    }

    /// Upstream's `LookupStruct`, which counts the uses.
    fn lookup_table(&mut self, name: &str) -> Option<TableId> {
        let id = self.declarations.table_names.get(name).copied()?;
        self.declarations.tables[id].uses += 1;
        Some(id)
    }

    fn lookup_undeclared_table(&mut self, name: &str) -> Option<TableId> {
        self.lookup_table(name)
            .filter(|&id| self.declarations.tables[id].is_undeclared)
    }

    /// The table that `name` refers to, which may be used before.
    fn find_table(&mut self, name: &str) -> Option<TableId> {
        let qualified = self.namespace().qualify(name);
        if let Some(id) = self.lookup_undeclared_table(name) {
            return Some(id);
        }
        if let Some(id) = self.lookup_table(&qualified) {
            return Some(id);
        }
        let in_parents = self.lookup(name, 1, |declarations, name| {
            declarations.table_names.get(name).copied()
        });
        if let Some(id) = in_parents {
            self.declarations.tables[id].uses += 1;
        }
        in_parents
    }

    /// The table that `name` refers to. If there is none yet, it is expected to
    /// be declared later, in the current namespace.
    fn use_table(&mut self, name: &str, location: impl FnOnce() -> String) -> TableId {
        if let Some(id) = self.find_table(name) {
            return id;
        }
        self.add_table(
            name.to_string(),
            Table {
                name: name.to_string(),
                first_use: location(),
                is_undeclared: true,
                ..Default::default()
            },
        )
    }

    fn add_table(&mut self, key: String, table: Table) -> TableId {
        let id = self.declarations.tables.len();
        self.declarations.tables.push(Table {
            namespace: self.current_namespace,
            uses: 1,
            ..table
        });
        self.declarations.table_order.push(id);
        self.declarations.table_names.entry(key).or_insert(id);
        id
    }

    /// Upstream's `StartStruct`.
    fn declare_table(&mut self, name: &str) -> Parsed<TableId> {
        let qualified = self.namespace().qualify(name);
        let id = if let Some(id) = self.lookup_undeclared_table(name) {
            let names = &mut self.declarations.table_names;
            names.remove(name);
            names.insert(qualified, id);
            id
        } else if let Some(id) = self.lookup_table(&qualified) {
            if !self.declarations.tables[id].is_undeclared {
                return Err(format!("datatype already exists: {qualified}"));
            }
            id
        } else {
            self.add_table(qualified, Table::default())
        };
        let namespace = self.current_namespace;
        let table = &mut self.declarations.tables[id];
        table.namespace = namespace;
        table.is_undeclared = false;
        table.name = name.to_string();
        // In the order of declaration, not of use.
        let order = &mut self.declarations.table_order;
        order.retain(|&other| other != id);
        order.push(id);
        Ok(id)
    }

    fn declare_enum(&mut self, name: &str, is_union: bool, comment: Vec<String>) -> Parsed<EnumId> {
        let qualified = self.namespace().qualify(name);
        if self.declarations.enum_names.contains_key(&qualified) {
            return Err(format!("enum already exists: {qualified}"));
        }
        let id = self.declarations.enums.len();
        self.declarations.enum_names.insert(qualified, id);
        self.declarations.enums.push(Enumeration {
            name: name.to_string(),
            namespace: self.current_namespace,
            is_union,
            comment,
            values: Vec::new(),
            is_imported: false,
        });
        Ok(id)
    }

    /// A name that is used before its declaration is taken for a table. Correct
    /// those that turned out to be enums.
    fn resolve_enums_used_early(&mut self) -> Parsed<()> {
        for id in self.declarations.table_order.clone() {
            let table = &self.declarations.tables[id];
            if !table.is_undeclared {
                continue;
            }
            let namespace = &self.declarations.namespaces[table.namespace];
            let found = (0..=namespace.components.len())
                .rev()
                .find_map(|count| self.lookup_enum(&namespace.qualify_with(&table.name, count)));
            let Some(found) = found else {
                return Err(format!(
                    "type referenced but not defined (check namespace): {}, originally at: {}",
                    table.name, table.first_use
                ));
            };
            let uses = table.uses;
            let corrected = self.replace_table_by_enum(id, found);
            if corrected != uses {
                return Err(format!(
                    "enum {} is used before its declaration, where only a table is expected",
                    self.declarations.enums[found].name
                ));
            }
            self.declarations.table_order.retain(|&other| other != id);
        }
        Ok(())
    }

    fn replace_table_by_enum(&mut self, id: TableId, found: EnumId) -> usize {
        let base = if self.declarations.enums[found].is_union {
            BaseType::UnionType
        } else {
            BaseType::Int
        };
        let mut corrected = 0;
        let fields = self.declarations.tables.iter_mut().flat_map(|table| {
            let fields = table.fields.iter_mut();
            fields.filter(|field| field.ty.table == Some(id))
        });
        for field in fields {
            field.ty = Type {
                base,
                table: None,
                enumeration: Some(found),
                ..field.ty
            };
            corrected += 1;
        }
        corrected
    }
}

struct FileParser<'s, 'a> {
    state: &'s mut State<'a>,
    path: &'s Path,
    lexer: Lexer<'s>,
    depth: usize,
}

impl<'s, 'a> FileParser<'s, 'a> {
    fn new(state: &'s mut State<'a>, path: &'s Path, source: &'s [u8]) -> Parsed<Self> {
        Ok(Self {
            state,
            path,
            lexer: Lexer::new(source, false)?,
            depth: 0,
        })
    }

    fn error<T>(&self, message: impl std::fmt::Display) -> Parsed<T> {
        Err(self.lexer.error(message))
    }

    /// Like [`Lexer::next`], for loops that skip until some token: the end of
    /// the file is an error.
    fn skip(&mut self) -> Parsed<()> {
        if self.lexer.token == Token::Eof {
            return self.error("unexpected end of file");
        }
        Ok(self.lexer.next()?)
    }

    fn accept(&mut self, symbol: u8) -> Parsed<bool> {
        let found = self.lexer.is(symbol);
        if found {
            self.lexer.next()?;
        }
        Ok(found)
    }

    fn identifier(&mut self) -> Parsed<String> {
        let name = self.lexer.text();
        self.lexer.expect(Token::Identifier)?;
        Ok(name)
    }

    /// `a.b.c`
    fn qualified_identifier(&mut self) -> Parsed<String> {
        let mut name = self.identifier()?;
        while self.accept(b'.')? {
            name = format!("{name}.{}", self.identifier()?);
        }
        Ok(name)
    }

    fn comment(&self) -> Vec<String> {
        let lines = self.lexer.doc_comment.iter();
        lines
            .map(|line| String::from_utf8_lossy(line).into_owned())
            .collect()
    }

    /// Read up to the first import of a file that is not parsed yet, or up to
    /// the first other declaration.
    fn find_next_import(&mut self) -> Parsed<Option<String>> {
        loop {
            if ["option", "syntax", "package"]
                .iter()
                .any(|name| self.lexer.is_identifier(name))
            {
                self.declaration()?;
            } else if self.lexer.is_identifier("import") || self.lexer.is_identifier("include") {
                self.lexer.next()?;
                if self.lexer.is_identifier("public") {
                    self.lexer.next()?;
                }
                let name = self.lexer.text().replace('\\', "/");
                self.lexer.expect(Token::String)?;
                if !self.is_parsed(&name) {
                    return Ok(Some(name));
                }
                self.lexer.expect_symbol(b';')?;
            } else {
                return Ok(None);
            }
        }
    }

    fn is_parsed(&self, name: &str) -> bool {
        let path = locate_import(self.path, name, &self.state.options.include_paths);
        // A file that cannot be read is reported when it is parsed.
        fs::read(&path).is_ok_and(|source| {
            let hash = file_hash(&path, &source);
            self.state.declarations.files.contains_key(&hash)
        })
    }

    fn parse_declarations(&mut self) -> Parsed<()> {
        while self.lexer.token != Token::Eof {
            self.declaration()?;
        }
        Ok(())
    }

    /// Upstream's `ParseProtoDecl`.
    fn declaration(&mut self) -> Parsed<()> {
        if self.lexer.token != Token::Identifier {
            return self.unknown_declaration();
        }
        match self.lexer.text().as_str() {
            "package" => self.package(),
            "message" => self.message(),
            "extend" => self.extension(),
            "enum" => {
                self.enumeration()?;
                self.accept(b';').map(drop)
            }
            "syntax" => {
                self.lexer.next()?;
                self.lexer.expect_symbol(b'=')?;
                self.lexer.expect(Token::String)?;
                Ok(self.lexer.expect_symbol(b';')?)
            }
            "option" => {
                self.option()?;
                Ok(self.lexer.expect_symbol(b';')?)
            }
            "service" => {
                self.lexer.next()?;
                self.lexer.expect(Token::Identifier)?;
                self.skip_value()
            }
            _ => self.unknown_declaration(),
        }
    }

    fn unknown_declaration(&self) -> Parsed<()> {
        self.error(format!(
            "don't know how to parse .proto declaration starting with {}",
            self.lexer.describe()
        ))
    }

    fn package(&mut self) -> Parsed<()> {
        self.lexer.next()?;
        let mut namespace = Namespace::default();
        if !self.lexer.is(b';') {
            let name = self.qualified_identifier()?;
            namespace.components = name.split('.').map(str::to_string).collect();
        }
        self.state.enter_namespace(namespace);
        Ok(self.lexer.expect_symbol(b';')?)
    }

    fn message(&mut self) -> Parsed<()> {
        let comment = self.comment();
        self.lexer.next()?;
        let name = self.identifier()?;
        let table = self
            .state
            .declare_table(&name)
            .map_err(|message| self.lexer.error(message))?;
        self.state.declarations.tables[table].comment = comment;
        // Nested declarations are in a namespace of their own.
        let parent = self.state.current_namespace;
        let mut namespace = self.state.namespace().clone();
        namespace.components.push(name);
        namespace.from_table += 1;
        self.state.enter_namespace(namespace);
        self.fields(table, false, false)?;
        self.state.current_namespace = parent;
        self.accept(b';').map(drop)
    }

    fn extension(&mut self) -> Parsed<()> {
        let comment = self.comment();
        self.lexer.next()?;
        self.accept(b'.')?;
        let name = self.qualified_identifier()?;
        let Some(table) = self.state.find_table(&name) else {
            return self.error(format!("cannot extend unknown message type: {name}"));
        };
        self.state.declarations.tables[table].comment = comment;
        self.fields(table, true, false)?;
        self.accept(b';').map(drop)
    }

    fn use_table(&mut self, name: &str) -> TableId {
        let location = || format!("{}:{}", self.path.display(), self.lexer.line);
        self.state.use_table(name, location)
    }

    /// Upstream's `ParseProtoFields`.
    fn fields(&mut self, table: TableId, is_extension: bool, in_oneof: bool) -> Parsed<()> {
        self.depth += 1;
        if self.depth > MAX_NESTING {
            return self.error("messages are nested too deep");
        }
        self.lexer.expect_symbol(b'{')?;
        while !self.lexer.is(b'}') {
            let keyword = match self.lexer.token {
                Token::Identifier => self.lexer.text(),
                _ => String::new(),
            };
            match keyword.as_str() {
                "message" | "extend" | "enum" => self.declaration()?,
                "extensions" => {
                    self.lexer.next()?;
                    self.lexer.expect(Token::Integer)?;
                    if self.lexer.token == Token::Identifier {
                        // `to` and the last number, or `max`.
                        self.lexer.next()?;
                        self.lexer.next()?;
                    }
                    self.lexer.expect_symbol(b';')?;
                }
                "option" => {
                    self.option()?;
                    self.lexer.expect_symbol(b';')?;
                }
                "reserved" => self.reserved_ids(table)?,
                "map" => self.map_field(table)?,
                _ => self.field(table, is_extension, in_oneof)?,
            }
        }
        self.depth -= 1;
        Ok(self.lexer.next()?)
    }

    fn reserved_ids(&mut self, table: TableId) -> Parsed<()> {
        self.lexer.next()?;
        let mut is_range = false;
        let mut from = 0;
        while !self.lexer.is(b';') {
            if self.lexer.token == Token::Integer {
                let Some(id) = field_id(&self.lexer.text()) else {
                    return self.error("Protobuf has non positive number in reserved ids");
                };
                let start = if is_range { from } else { id };
                let reserved = &mut self.state.declarations.tables[table].reserved_ids;
                reserved.push(start..=id);
                is_range = false;
                from = id;
            }
            is_range |= self.lexer.text == b"to";
            self.skip()?;
        }
        Ok(self.lexer.next()?)
    }

    fn field(&mut self, table: TableId, is_extension: bool, in_oneof: bool) -> Parsed<()> {
        let comment = self.comment();
        let mut label = String::new();
        if !in_oneof
            && ["optional", "required", "repeated", "oneof"]
                .iter()
                .any(|label| self.lexer.is_identifier(label))
        {
            label = self.lexer.text();
            self.lexer.next()?;
        }
        let is_oneof = label == "oneof";
        let mut anonymous = None;
        let mut oneof_union = None;
        let mut ty = if is_oneof && self.state.options.oneof_union {
            let name = format!("{}Union", upper_camel_case(&self.lexer.text()));
            let union = self
                .state
                .declare_enum(&name, true, self.comment())
                .map_err(|message| self.lexer.error(message))?;
            oneof_union = Some(union);
            Type {
                enumeration: Some(union),
                ..Type::new(BaseType::Union)
            }
        } else if is_oneof || self.lexer.is_identifier("group") {
            if !is_oneof {
                self.lexer.next()?;
            }
            let name = format!("Anonymous{}", self.state.anonymous_tables);
            self.state.anonymous_tables += 1;
            let id = self
                .state
                .declare_table(&name)
                .map_err(|message| self.lexer.error(message))?;
            anonymous = Some(id);
            Type::table(id)
        } else {
            self.proto_type()?
        };
        if label == "repeated" {
            if ty.is_vector {
                // `repeated bytes`: there are no vectors of vectors.
                ty = Type::new(BaseType::String);
            }
            ty = ty.into_vector();
        }
        let name = self.identifier()?;
        let mut id = String::new();
        if !is_oneof {
            self.lexer.expect_symbol(b'=')?;
            id = self.lexer.text();
            self.lexer.expect(Token::Integer)?;
        }
        let index = self.add_field(table, &name, ty, is_extension)?;
        let is_scalar = !ty.is_vector && ty.base.is_scalar();
        let constant = self.field_options(ty)?;
        let field = &mut self.state.declarations.tables[table].fields[index];
        field.comment = comment;
        // An extension does not change the id of a field.
        field.id.get_or_insert(id);
        field.required |= label == "required" && !is_scalar;
        if let Some(constant) = constant {
            field.constant = constant;
        }
        if let Some(anonymous) = anonymous {
            self.fields(anonymous, false, is_oneof)?;
            self.accept(b';').map(drop)
        } else if let Some(union) = oneof_union {
            self.union_members(union, &name)?;
            self.accept(b';').map(drop)
        } else {
            Ok(self.lexer.expect_symbol(b';')?)
        }
    }

    /// The index of the new field. An extension may repeat a field.
    fn add_field(
        &mut self,
        table: TableId,
        name: &str,
        ty: Type,
        may_exist: bool,
    ) -> Parsed<usize> {
        let fields = &mut self.state.declarations.tables[table].fields;
        let known = fields.iter().position(|field| field.name == name);
        if known.is_some() && !may_exist {
            return self.error(format!("field already exists: {name}"));
        }
        Ok(known.unwrap_or_else(|| {
            fields.push(Field {
                name: name.to_string(),
                ty,
                comment: Vec::new(),
                constant: "0".to_string(),
                id: None,
                required: false,
                key: false,
            });
            fields.len() - 1
        }))
    }

    /// Read `[default = 1, ...]` and return the default value, unless it is the
    /// name of an enum value, which cannot be converted.
    fn field_options(&mut self, ty: Type) -> Parsed<Option<String>> {
        let mut constant = None;
        if !self.accept(b'[')? {
            return Ok(constant);
        }
        loop {
            let key = self.lexer.text();
            self.option_name()?;
            self.lexer.expect_symbol(b'=')?;
            let value = self.lexer.text();
            self.skip_value()?;
            if key == "default" {
                let starts_a_number =
                    value.starts_with(|first: char| "0123456789-+.".contains(first));
                let is_scalar = !ty.is_vector && ty.base.is_scalar();
                if value == "inf" && !ty.is_vector && ty.base.is_float() {
                    constant = Some("+inf".to_string());
                } else if (is_scalar && starts_a_number) || value == "true" {
                    constant = Some(value);
                }
            }
            if !self.accept(b',')? {
                break;
            }
        }
        self.lexer.expect_symbol(b']')?;
        Ok(constant)
    }

    /// Read the fields of a `oneof` as the members of a union.
    fn union_members(&mut self, union: EnumId, oneof: &str) -> Parsed<()> {
        // Only holds the fields; it is not a declaration.
        let members = self.state.declarations.tables.len();
        self.state.declarations.tables.push(Table::default());
        self.fields(members, false, true)?;
        let fields = std::mem::take(&mut self.state.declarations.tables[members].fields);
        for (index, field) in fields.into_iter().enumerate() {
            if field.ty.is_vector || field.ty.base != BaseType::Table {
                return self.error(format!(
                    "oneof '{oneof}' cannot be mapped to a union because member '{}' is not a table type.",
                    field.name
                ));
            }
            let value = u8::try_from(index).map_err(|_| {
                self.lexer
                    .error(format!("oneof '{oneof}' has too many members"))
            })?;
            let values = &mut self.state.declarations.enum_mut(union).values;
            values.push(EnumValue {
                name: field.name,
                value: i64::from(value),
                ty: Some(field.ty),
                comment: field.comment,
            });
        }
        Ok(())
    }

    /// Upstream's `ParseProtoMapField`: a map is a vector of entries.
    fn map_field(&mut self, table: TableId) -> Parsed<()> {
        self.lexer.next()?;
        self.lexer.expect_symbol(b'<')?;
        let key = self.flatbuffers_type()?;
        self.lexer.expect_symbol(b',')?;
        let value = self.flatbuffers_type()?;
        self.lexer.expect_symbol(b'>')?;
        let name = self.identifier()?;
        self.lexer.expect_symbol(b'=')?;
        let id = self.lexer.text();
        self.lexer.expect(Token::Integer)?;
        self.lexer.expect_symbol(b';')?;

        let entry = self
            .state
            .declare_table(&format!("{}Entry", upper_camel_case(&name)))
            .map_err(|message| self.lexer.error(message))?;
        let key_index = self.add_field(entry, "key", key, false)?;
        self.state.declarations.tables[entry].fields[key_index].key = true;
        self.add_field(entry, "value", value, false)?;
        let index = self.add_field(table, &name, Type::table(entry).into_vector(), false)?;
        self.state.declarations.tables[table].fields[index].id = Some(id);
        Ok(())
    }

    /// Upstream's `ParseTypeFromProtoType`.
    fn proto_type(&mut self) -> Parsed<Type> {
        let ty = match self.lexer.text().as_str() {
            "float" => Type::new(BaseType::Float),
            "double" => Type::new(BaseType::Double),
            "int32" | "sint32" | "sfixed32" => Type::new(BaseType::Int),
            "int64" | "sint64" | "sfixed64" => Type::new(BaseType::Long),
            "uint32" | "fixed32" => Type::new(BaseType::UInt),
            "uint64" | "fixed64" => Type::new(BaseType::ULong),
            "bool" => Type::new(BaseType::Bool),
            "string" => Type::new(BaseType::String),
            "bytes" => Type::new(BaseType::UByte).into_vector(),
            _ => {
                self.accept(b'.')?;
                return self.declared_type();
            }
        };
        self.lexer.expect(Token::Identifier)?;
        Ok(ty)
    }

    /// The key and value of a map. Upstream reads them as FlatBuffers types, so
    /// `bytes`, `sint32` and the like are not known here.
    fn flatbuffers_type(&mut self) -> Parsed<Type> {
        if self.lexer.token != Token::Identifier {
            return self.error("illegal type syntax");
        }
        let base = match self.lexer.text().as_str() {
            "bool" => BaseType::Bool,
            "byte" | "int8" => BaseType::Byte,
            "ubyte" | "uint8" => BaseType::UByte,
            "short" | "int16" => BaseType::Short,
            "ushort" | "uint16" => BaseType::UShort,
            "int" | "int32" => BaseType::Int,
            "uint" | "uint32" => BaseType::UInt,
            "long" | "int64" => BaseType::Long,
            "ulong" | "uint64" => BaseType::ULong,
            "float" | "float32" => BaseType::Float,
            "double" | "float64" => BaseType::Double,
            "string" => BaseType::String,
            _ => return self.declared_type(),
        };
        self.lexer.next()?;
        Ok(Type::new(base))
    }

    fn declared_type(&mut self) -> Parsed<Type> {
        let name = self.qualified_identifier()?;
        let Some(id) = self.state.lookup_enum(&name) else {
            return Ok(Type::table(self.use_table(&name)));
        };
        let base = if self.state.declarations.enums[id].is_union {
            BaseType::Union
        } else {
            BaseType::Int
        };
        Ok(Type {
            enumeration: Some(id),
            ..Type::new(base)
        })
    }

    /// Upstream's `ParseEnum` in proto mode.
    fn enumeration(&mut self) -> Parsed<()> {
        let comment = self.comment();
        self.lexer.next()?;
        let name = self.identifier()?;
        let id = self
            .state
            .declare_enum(&name, false, comment)
            .map_err(|message| self.lexer.error(message))?;
        self.lexer.expect_symbol(b'{')?;
        let mut values: Vec<EnumValue> = Vec::new();
        while !self.lexer.is(b'}') {
            if self.lexer.is_identifier("option") {
                self.option()?;
            } else {
                let value = self.enum_value(values.last())?;
                if values.iter().any(|other| other.name == value.name) {
                    return self.error(format!("enum value already exists: {}", value.name));
                }
                values.push(value);
            }
            if !self.accept(b';')? {
                break;
            }
        }
        self.lexer.expect_symbol(b'}')?;
        if values.is_empty() {
            return self.error("incomplete enum declaration, values not found");
        }
        values.sort_by(|a, b| (a.value, &a.name).cmp(&(b.value, &b.name)));
        // Aliases are dropped, except that upstream refuses them for the lowest
        // value.
        if let [first, second, ..] = values.as_slice() {
            if first.value == second.value {
                return self.error(format!(
                    "all enum values must be unique: {} and {} are both {}",
                    first.name, second.name, first.value
                ));
            }
        }
        values.dedup_by_key(|value| value.value);
        self.state.declarations.enum_mut(id).values = values;
        Ok(())
    }

    fn enum_value(&mut self, previous: Option<&EnumValue>) -> Parsed<EnumValue> {
        let comment = self.comment();
        let name = self.identifier()?;
        let mut value = previous.map_or(0, |previous| previous.value + 1);
        let mut text = value.to_string();
        if self.accept(b'=')? {
            text = self.lexer.text();
            self.lexer.expect(Token::Integer)?;
            value = integer(&text).unwrap_or(i64::MAX);
        }
        if i32::try_from(value).is_err() {
            return self.error(format!("enum value does not fit, \"{text}\""));
        }
        if self.lexer.is(b'[') {
            while !self.lexer.is(b']') {
                self.skip()?;
            }
            self.lexer.next()?;
        }
        Ok(EnumValue {
            name,
            value,
            ty: None,
            comment,
        })
    }

    fn option(&mut self) -> Parsed<()> {
        self.lexer.next()?;
        self.option_name()?;
        self.lexer.expect_symbol(b'=')?;
        self.skip_value()
    }

    /// Skip `name` or `(a.b).c`.
    fn option_name(&mut self) -> Parsed<()> {
        if !self.accept(b'(')? {
            return Ok(self.lexer.expect(Token::Identifier)?);
        }
        while self.lexer.is(b'.') || self.lexer.token == Token::Identifier {
            self.lexer.next()?;
        }
        self.lexer.expect_symbol(b')')?;
        while self.accept(b'.')? {
            self.lexer.expect(Token::Identifier)?;
        }
        Ok(())
    }

    /// Skip a single token, or a block in braces.
    fn skip_value(&mut self) -> Parsed<()> {
        let mut nesting = 0_usize;
        loop {
            if self.lexer.is(b'{') {
                nesting += 1;
            } else if self.lexer.is(b'}') {
                nesting = nesting.saturating_sub(1);
            }
            self.skip()?;
            if nesting == 0 {
                return Ok(());
            }
        }
    }
}

/// The value of an integer constant. A leading zero does not mean octal.
fn integer(text: &str) -> Option<i64> {
    let digits = text.trim_start_matches(['+', '-']);
    let hex = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"));
    let magnitude = match hex {
        Some(hex) => i128::from_str_radix(hex, 16),
        None => digits.parse(),
    }
    .ok()?;
    let value = if text.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    i64::try_from(value).ok()
}

/// A field id that FlatBuffers can hold.
pub(super) fn field_id(text: &str) -> Option<u16> {
    integer(text).and_then(|id| u16::try_from(id).ok())
}

/// Upstream's `ToCamelCase` with an upper case start.
fn upper_camel_case(name: &str) -> String {
    let mut result = String::new();
    let mut characters = name.chars().peekable();
    let mut is_first = true;
    while let Some(character) = characters.next() {
        let starts_word = character == '_' && characters.peek().is_some();
        if is_first && character == '_' {
            result.push(character);
            if let Some(next) = characters.next_if(char::is_ascii_alphabetic) {
                result.push(next.to_ascii_uppercase());
            }
        } else if is_first {
            result.push(character.to_ascii_uppercase());
        } else if starts_word {
            result.extend(characters.next().map(|next| next.to_ascii_uppercase()));
        } else {
            result.push(character);
        }
        is_first = false;
    }
    result
}

#[cfg(test)]
mod tests {
    use super::{integer, upper_camel_case};

    #[test]
    fn camel_case_keeps_outer_underscores() {
        // Arrange
        let names = ["foo_bar", "_foo__bar_", "fooBar", "f_1"];

        // Act
        let converted = names.map(upper_camel_case);

        // Assert
        assert_eq!(converted, ["FooBar", "_Foo_bar_", "FooBar", "F1"]);
    }

    #[test]
    fn integers_are_decimal_or_hexadecimal() {
        // Arrange
        let texts = ["-010", "+0x1F", "9223372036854775808"];

        // Act
        let values = texts.map(integer);

        // Assert
        assert_eq!(values, [Some(-10), Some(31), None]);
    }
}
