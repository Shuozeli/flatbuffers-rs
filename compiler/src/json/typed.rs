//! Reads JSON text with the schema at hand, by the exact rules of upstream. A
//! port of the JSON part of upstream's `idl_parser.cpp` (Apache-2.0).
//!
//! [`super::parse_json_source`] reads any JSON and leaves the checks to the
//! encoder. This reader knows the type of every value, so it also takes the
//! format of Protocol Buffers text and functions such as `cos(rad(180))`, and
//! it refuses what upstream refuses, such as `1.0` for an integer.

use flatc_rs_schema::resolved::{
    ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use flatc_rs_schema::BaseType;
use serde_json::{Map, Value};

use super::decoder::{is_flexbuffer, nested_table_index};
use super::source::{flexbuffer_key, mark_bytes};
use crate::flexbuffers::{parse_value, FlexBufferError};
use crate::idl_lexer::{float_constant, Lexer, Token};

const MAX_DEPTH: usize = 64;

/// The parser options of upstream that matter for JSON.
#[derive(Debug, Clone, Default)]
pub struct TypedJsonOptions {
    /// Keys need quotes, and there is no trailing comma.
    pub strict: bool,
    /// There are no commas, and no `:` in front of `{` and `[`.
    pub protobuf_ascii: bool,
    /// Skip fields that are not in the schema.
    pub skip_unknown: bool,
    /// Accept an array of bytes for a field with a nested FlatBuffer.
    pub nested_bytes: bool,
    pub allow_non_utf8: bool,
    /// Accept anything after the object.
    pub ignore_trailing_text: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct TypedJson {
    /// For [`super::json_to_binary_with_opts`]. It may contain marked strings,
    /// so it is not meant for anything else.
    pub value: Value,
    /// How many bytes of the source belong to the object and what is in front
    /// of it.
    pub length: usize,
}

type Parsed<T> = Result<T, String>;

/// Read one object of the table with the index `root`.
pub fn read_typed_json(
    source: &[u8],
    schema: &ResolvedSchema,
    root: Option<usize>,
    options: &TypedJsonOptions,
) -> Result<TypedJson, String> {
    let mut reader = Reader {
        lexer: Lexer::new(source, options.allow_non_utf8)?,
        schema,
        options,
        length: 0,
    };
    if !reader.lexer.is(b'{') {
        reader.lexer.expect_symbol(b'{')?;
    }
    let root = root.ok_or_else(|| reader.error("no root type set to parse json with"))?;
    let value = reader.table(root, 1)?;
    if !options.ignore_trailing_text {
        reader.lexer.expect(Token::Eof)?;
    }
    Ok(TypedJson {
        value,
        length: reader.length,
    })
}

struct Reader<'a> {
    lexer: Lexer<'a>,
    schema: &'a ResolvedSchema,
    options: &'a TypedJsonOptions,
    /// Where the last token ended that was taken.
    length: usize,
}

/// The fields of one object, as far as they were read.
struct Fields<'a> {
    object: &'a ResolvedObject,
    values: Map<String, Value>,
}

impl<'a> Reader<'a> {
    fn error(&self, message: impl std::fmt::Display) -> String {
        self.lexer.error(message)
    }

    fn next(&mut self) -> Parsed<()> {
        self.length = self.lexer.end();
        self.lexer.next()
    }

    fn expect(&mut self, token: Token) -> Parsed<()> {
        self.length = self.lexer.end();
        self.lexer.expect(token)
    }

    fn check_depth(&self, depth: usize) -> Parsed<()> {
        if depth > MAX_DEPTH {
            return Err(self.error(format!("maximum parsing depth {MAX_DEPTH} reached")));
        }
        Ok(())
    }

    fn comma(&mut self) -> Parsed<()> {
        if self.options.protobuf_ascii {
            return Ok(());
        }
        self.expect(Token::Symbol(b','))
    }

    fn is_null(&self) -> bool {
        self.lexer.is_identifier("null")
    }

    /// Read what is between brackets, with `element` for every element.
    fn list(
        &mut self,
        close: u8,
        mut element: impl FnMut(&mut Self, usize) -> Parsed<()>,
    ) -> Parsed<usize> {
        self.next()?;
        let mut count = 0;
        loop {
            if self.lexer.is(close) && (count == 0 || !self.options.strict) {
                break;
            }
            element(self, count)?;
            count += 1;
            if self.lexer.is(close) {
                break;
            }
            self.comma()?;
        }
        self.next()?;
        Ok(count)
    }

    /// Read a key and the `:` after it.
    fn key(&mut self) -> Parsed<String> {
        let name = self.lexer.text();
        if self.lexer.token == Token::String || self.options.strict {
            self.expect(Token::String)?;
        } else {
            self.expect(Token::Identifier)?;
        }
        let starts_group = self.lexer.is(b'{') || self.lexer.is(b'[');
        if !(self.options.protobuf_ascii && starts_group) {
            self.expect(Token::Symbol(b':'))?;
        }
        Ok(name)
    }

    /// Read an object with field names, or an array with all fields in order.
    fn table(&mut self, index: usize, depth: usize) -> Parsed<Value> {
        self.check_depth(depth)?;
        let schema = self.schema;
        let object = schema
            .objects
            .get(index)
            .ok_or_else(|| self.error("the type is not in the schema"))?;
        let mut fields = Fields {
            object,
            values: Map::new(),
        };
        let mut found = Vec::new();
        if self.lexer.is(b'[') {
            let count = self.list(b']', |reader, position| {
                let Some(field) = object.fields.get(position) else {
                    return Err(reader.error("too many unnamed fields in nested array"));
                };
                found.push(field);
                reader.field(field, &mut fields, depth)
            })?;
            if count != object.fields.len() {
                return Err(self.error("wrong number of unnamed fields in table vector"));
            }
        } else {
            if !self.lexer.is(b'{') {
                self.expect(Token::Symbol(b'{'))?;
            }
            self.list(b'}', |reader, _| {
                let name = reader.key()?;
                if name == "$schema" {
                    return reader.expect(Token::String);
                }
                let Some(field) = object.fields.iter().find(|field| field.name == name) else {
                    if reader.options.skip_unknown {
                        return reader.skip_value(depth + 1);
                    }
                    return Err(reader.error(format!("unknown field: {name}")));
                };
                if reader.is_null() && !field.type_.base_type.is_scalar() {
                    return reader.next();
                }
                reader.field(field, &mut fields, depth)?;
                if found.iter().any(|other| other.name == name) {
                    return Err(reader.error(format!("field set more than once: {name}")));
                }
                found.push(field);
                Ok(())
            })?;
        }
        let is_missing = |field: &&ResolvedField| {
            field.must_be_present() && !found.iter().any(|other| other.name == field.name)
        };
        if let Some(field) = object.fields.iter().find(is_missing) {
            return Err(self.error(format!(
                "required field is missing: {} in {}",
                field.name, object.name
            )));
        }
        if object.is_struct && found.len() != object.fields.len() {
            return Err(self.error(format!(
                "struct: wrong number of initializers: {}",
                object.name
            )));
        }
        Ok(Value::Object(fields.values))
    }

    /// Read the value of `field` into `fields`.
    fn field(
        &mut self,
        field: &'a ResolvedField,
        fields: &mut Fields<'a>,
        depth: usize,
    ) -> Parsed<()> {
        let value = if is_flexbuffer(field) {
            let buffer =
                parse_value(&mut self.lexer, self.options.strict).map_err(|error| match error {
                    FlexBufferError::Json(message) => message,
                    other => self.error(other),
                })?;
            let key = flexbuffer_key(&field.name);
            fields
                .values
                .insert(key, Value::String(mark_bytes(&buffer)));
            // The encoder takes the buffer.
            Value::Bool(true)
        } else {
            let nested = nested_table_index(self.schema, fields.object, field)
                .map_err(|error| self.error(error))?;
            match nested {
                Some(_) if self.lexer.is(b'[') && !self.options.nested_bytes => {
                    return Err(self.error(
                        "cannot parse nested_flatbuffer as bytes unless --json-nested-bytes is set",
                    ));
                }
                Some(index) if !self.lexer.is(b'[') => self.table(index, depth + 1)?,
                _ => self.value(field, fields, depth)?,
            }
        };
        fields.values.insert(field.name.clone(), value);
        Ok(())
    }

    fn value(
        &mut self,
        field: &'a ResolvedField,
        fields: &mut Fields<'a>,
        depth: usize,
    ) -> Parsed<Value> {
        let ty = &field.type_;
        match ty.base_type {
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64
                if ty.element_type == Some(BaseType::BASE_TYPE_UNION) =>
            {
                self.union_vector(field, fields, depth)
            }
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64 => self
                .array(field, &element_type(ty), depth)
                .map(Value::Array),
            BaseType::BASE_TYPE_ARRAY => {
                let values = self.array(field, &element_type(ty), depth)?;
                if u32::try_from(values.len()).ok() != ty.fixed_length {
                    return Err(self.error("Fixed-length array size is incorrect."));
                }
                Ok(Value::Array(values))
            }
            BaseType::BASE_TYPE_UNION => {
                let type_name = format!("{}_type", field.name);
                let mut type_value = fields.values.get(&type_name).cloned();
                if type_value.is_none() {
                    type_value = match other_union_type(field, fields) {
                        // The own type field may still follow.
                        Some(other) => {
                            let start = (self.lexer.clone(), self.length);
                            let own = self.union_type_after_value(&type_name, fields.object, depth);
                            (self.lexer, self.length) = start;
                            Some(own.ok().flatten().unwrap_or(other))
                        }
                        None => self.union_type_after_value(&type_name, fields.object, depth)?,
                    };
                    if let Some(value) = &type_value {
                        fields.values.insert(type_name, value.clone());
                    }
                }
                let type_value = type_value.ok_or_else(|| {
                    self.error(format!(
                        "missing type field for this union value: {}",
                        field.name
                    ))
                })?;
                self.union_value(field, &type_value, depth)
            }
            _ => self.element(field, ty, depth),
        }
    }

    fn array(
        &mut self,
        field: &'a ResolvedField,
        element: &ResolvedType,
        depth: usize,
    ) -> Parsed<Vec<Value>> {
        if !self.lexer.is(b'[') {
            self.expect(Token::Symbol(b'['))?;
        }
        let mut values = Vec::new();
        self.list(b']', |reader, _| {
            values.push(reader.element(field, element, depth)?);
            Ok(())
        })?;
        Ok(values)
    }

    /// Read a value that is neither a vector nor a union.
    fn element(
        &mut self,
        field: &'a ResolvedField,
        ty: &ResolvedType,
        depth: usize,
    ) -> Parsed<Value> {
        match ty.base_type {
            BaseType::BASE_TYPE_STRUCT | BaseType::BASE_TYPE_TABLE => {
                self.table(type_index(ty), depth + 1)
            }
            BaseType::BASE_TYPE_STRING => self.string(),
            _ => {
                let has_hash = field.attributes.as_ref().is_some_and(|a| a.has("hash"));
                if has_hash && matches!(self.lexer.token, Token::Identifier | Token::String) {
                    // The encoder does the hashing.
                    let value = string_value(&self.lexer.text);
                    self.next()?;
                    return Ok(value);
                }
                self.scalar(&field.name, ty, depth)
            }
        }
    }

    fn string(&mut self) -> Parsed<Value> {
        let value = string_value(&self.lexer.text);
        self.expect(Token::String)?;
        Ok(value)
    }

    /// Many writers sort the keys, so the type may be the next field after the
    /// value. Look for it there and come back.
    fn union_type_after_value(
        &mut self,
        type_name: &str,
        object: &'a ResolvedObject,
        depth: usize,
    ) -> Parsed<Option<Value>> {
        let (start, length) = (self.lexer.clone(), self.length);
        self.skip_value(depth + 1)?;
        self.comma()?;
        let is_type = self.lexer.text == type_name.as_bytes();
        if self.lexer.token == Token::String {
            self.next()?;
        } else {
            self.expect(Token::Identifier)?;
        }
        let field = object.fields.iter().find(|field| field.name == type_name);
        let value = match field.filter(|_| is_type) {
            Some(field) => {
                self.expect(Token::Symbol(b':'))?;
                Some(self.scalar(&field.name, &field.type_, depth + 1)?)
            }
            None => None,
        };
        self.lexer = start;
        self.length = length;
        Ok(value)
    }

    fn union_value(
        &mut self,
        field: &'a ResolvedField,
        type_value: &Value,
        depth: usize,
    ) -> Parsed<Value> {
        let union_def = self.enum_of(&field.type_);
        // A `ulong` is stored by its bits.
        let id = type_value
            .as_i64()
            .or_else(|| type_value.as_u64().map(|value| value as i64));
        let variant = union_def
            .iter()
            .flat_map(|union_def| &union_def.values)
            .find(|variant| Some(variant.value) == id && variant.value != 0);
        match variant.and_then(|variant| variant.union_type.as_ref()) {
            Some(ty) => self.element(field, ty, depth),
            None => Err(self.error(format!("illegal type id for: {}", field.name))),
        }
    }

    fn union_vector(
        &mut self,
        field: &'a ResolvedField,
        fields: &Fields<'a>,
        depth: usize,
    ) -> Parsed<Value> {
        let types = fields.values.get(&format!("{}_type", field.name));
        let Some(Value::Array(types)) = types else {
            return Err(self.error(format!(
                "missing type field for this union value: {}",
                field.name
            )));
        };
        if !self.lexer.is(b'[') {
            self.expect(Token::Symbol(b'['))?;
        }
        let mut values = Vec::new();
        self.list(b']', |reader, position| {
            let type_value = types.get(position).ok_or_else(|| {
                reader.error(format!(
                    "union types vector smaller than union values vector for: {}",
                    field.name
                ))
            })?;
            values.push(reader.union_value(field, type_value, depth)?);
            Ok(())
        })?;
        Ok(Value::Array(values))
    }

    /// Upstream's `SkipAnyJsonValue`.
    fn skip_value(&mut self, depth: usize) -> Parsed<()> {
        self.check_depth(depth)?;
        match self.lexer.token {
            Token::Symbol(b'{') => self
                .list(b'}', |reader, _| {
                    reader.key()?;
                    reader.skip_value(depth + 1)
                })
                .map(|_| ()),
            Token::Symbol(b'[') => self
                .list(b']', |reader, _| reader.skip_value(depth + 1))
                .map(|_| ()),
            Token::String | Token::Integer | Token::Float => self.next(),
            Token::Identifier
                if matches!(
                    self.lexer.text().as_str(),
                    "true" | "false" | "null" | "inf"
                ) =>
            {
                self.next()
            }
            _ => Err(self.error(format!(
                "cannot parse value starting with: {}",
                self.lexer.describe()
            ))),
        }
    }

    fn enum_of(&self, ty: &ResolvedType) -> Option<&'a ResolvedEnum> {
        let index = ty.index.and_then(|index| usize::try_from(index).ok())?;
        self.schema.enums.get(index)
    }

    /// Upstream's `ParseSingleValue`.
    fn scalar(&mut self, name: &str, ty: &ResolvedType, depth: usize) -> Parsed<Value> {
        let base_type = ty.base_type;
        let is_float = is_float(base_type);
        let mut sign = "";
        if let Token::Symbol(symbol @ (b'+' | b'-')) = self.lexer.token {
            self.next()?;
            if self.lexer.token != Token::Identifier {
                return Err(self.error("constant name expected"));
            }
            sign = if symbol == b'-' { "-" } else { "+" };
        }
        let token = self.lexer.token;
        if token == Token::Identifier && self.lexer.is_call() {
            let function = format!("{sign}{}", self.lexer.text());
            return self.function(&function, name, ty, depth);
        }
        let mut text = self.lexer.borrowed_text();
        if !sign.is_empty() {
            text.to_mut().insert_str(0, sign);
        }
        if token == Token::String && !self.lexer.is_plain_string() {
            return Err(self.error(format!(
                "type mismatch or invalid value, an initializer of non-string field must be \
                 trivial ASCII string: type: {}, name: {name}, value: {text}",
                type_name(base_type)
            )));
        }
        let value = match token {
            Token::Identifier | Token::String => {
                if base_type == BaseType::BASE_TYPE_BOOL && (text == "true" || text == "false") {
                    Value::Bool(text == "true")
                } else if text == "null" {
                    if !self.is_optional(name, ty) {
                        return Err(self.error("invalid number: \"null\""));
                    }
                    Value::Null
                } else if !is_float
                    && base_type != BaseType::BASE_TYPE_BOOL
                    && text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                {
                    self.enum_names(&text, ty)?
                } else {
                    let text = match token {
                        Token::String => text.trim_end_matches(' '),
                        _ => &text,
                    };
                    self.number(text, base_type)?
                }
            }
            Token::Integer => self.number(&text, base_type)?,
            Token::Float if is_float => self.number(&text, base_type)?,
            _ => {
                return Err(self.error(format!(
                    "Cannot assign token starting with '{}' to value of <{}> type.",
                    self.lexer.describe(),
                    type_name(base_type)
                )))
            }
        };
        self.next()?;
        Ok(value)
    }

    /// Only a table field can be optional, which `name` is one of then.
    fn is_optional(&self, name: &str, ty: &ResolvedType) -> bool {
        let fields = self.schema.objects.iter().flat_map(|object| &object.fields);
        fields
            .filter(|field| field.name == name && field.type_ == *ty)
            .any(|field| field.is_optional)
    }

    /// The names of one or more values, such as `Red Blue`. Without an enum
    /// type each has the name of its enum in front, as in `Color.Red`.
    fn enum_names(&self, names: &str, ty: &ResolvedType) -> Parsed<Value> {
        let enum_def = self.enum_of(ty);
        let mut bits = 0;
        for name in names.split(' ') {
            let (enum_def, value_name) = match enum_def {
                Some(enum_def) => (enum_def, name),
                None => {
                    let (enum_name, value_name) = name.split_once('.').ok_or_else(|| {
                        self.error("enum values need to be qualified by an enum type")
                    })?;
                    let mut enums = self.schema.enums.iter();
                    let enum_def = enums
                        .find(|enum_def| enum_def.name == enum_name)
                        .ok_or_else(|| self.error(format!("unknown enum: {enum_name}")))?;
                    (enum_def, value_name)
                }
            };
            let mut values = enum_def.values.iter();
            let value = values
                .find(|value| {
                    value.name == value_name || value.name.replace('.', "_") == value_name
                })
                .ok_or_else(|| self.error(format!("unknown enum value: {name}")))?;
            bits |= value.value;
        }
        Ok(match ty.base_type {
            // The schema has the bits of a `ulong`.
            BaseType::BASE_TYPE_U_LONG => (bits as u64).into(),
            _ => bits.into(),
        })
    }

    /// Upstream's `atot`.
    fn number(&self, text: &str, base_type: BaseType) -> Parsed<Value> {
        let invalid = || self.error(format!("invalid number: \"{text}\""));
        if is_float(base_type) {
            return float_value(text, base_type).ok_or_else(|| {
                let digits = text.trim_start().trim_start_matches(['+', '-']);
                if digits.starts_with("0x") || digits.starts_with("0X") {
                    return self.error(format!(
                        "invalid number, the exponent suffix of hexadecimal floating-point \
                         literals is mandatory: \"{text}\""
                    ));
                }
                invalid()
            });
        }
        let value = integer(text).ok_or_else(invalid)?;
        let (low, high) = limits(base_type);
        if !(low..=high).contains(&value) {
            return Err(self.error(format!(
                "invalid number: \"{text}\", constant does not fit [{low}; {high}]"
            )));
        }
        Ok(match (i64::try_from(value), u64::try_from(value)) {
            (Ok(value), _) if base_type == BaseType::BASE_TYPE_BOOL => (value != 0).into(),
            (Ok(value), _) => value.into(),
            (_, Ok(value)) => value.into(),
            _ => return Err(invalid()),
        })
    }

    /// A conversion function such as `rad(180)`.
    fn function(
        &mut self,
        function: &str,
        name: &str,
        ty: &ResolvedType,
        depth: usize,
    ) -> Parsed<Value> {
        self.check_depth(depth)?;
        if !is_float(ty.base_type) {
            return Err(self.error(format!(
                "{function}: type of argument mismatch, expecting: double, found: {}, name: {name}",
                type_name(ty.base_type)
            )));
        }
        self.next()?;
        self.expect(Token::Symbol(b'('))?;
        let argument = self.scalar(name, ty, depth + 1)?;
        self.expect(Token::Symbol(b')'))?;
        let x = match &argument {
            Value::String(text) => float_constant(text).unwrap_or(f64::NAN),
            value => value.as_f64().unwrap_or(f64::NAN),
        };
        let result = match function {
            "deg" => x.to_degrees(),
            "rad" => x.to_radians(),
            "sin" => x.sin(),
            "cos" => x.cos(),
            "tan" => x.tan(),
            "asin" => x.asin(),
            "acos" => x.acos(),
            "atan" => x.atan(),
            _ => {
                return Err(self.error(format!(
                    "Unknown conversion function: {function}, field name: {name}"
                )))
            }
        };
        // Upstream writes the result with 12 digits and reads that again.
        self.number(&format!("{result:.12}"), ty.base_type)
    }
}

/// The type of another field with the same union. Upstream takes the one that it
/// read last if a union has no type field, and leaves the type out of the
/// buffer. Here it is written, so that the value can be read.
fn other_union_type(field: &ResolvedField, fields: &Fields) -> Option<Value> {
    let candidates = fields.object.fields.iter().rev().filter(|other| {
        other.type_.base_type == BaseType::BASE_TYPE_U_TYPE
            && other.type_.index == field.type_.index
    });
    let mut values = candidates.filter_map(|other| fields.values.get(&other.name));
    values.next().cloned()
}

/// The index of a table or struct. Without one it is an index that is not there.
fn type_index(ty: &ResolvedType) -> usize {
    ty.index
        .and_then(|index| usize::try_from(index).ok())
        .unwrap_or(usize::MAX)
}

fn element_type(ty: &ResolvedType) -> ResolvedType {
    ResolvedType {
        base_type: ty.element_type_or_none(),
        element_type: None,
        fixed_length: None,
        ..*ty
    }
}

fn string_value(text: &[u8]) -> Value {
    Value::String(match std::str::from_utf8(text) {
        Ok(text) => text.to_string(),
        Err(_) => mark_bytes(text),
    })
}

fn is_float(base_type: BaseType) -> bool {
    matches!(
        base_type,
        BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE
    )
}

/// An integer as `strtoll` reads it: with leading spaces, a sign and `0x`. One
/// that is too large for any type is still out of range.
fn integer(text: &str) -> Option<i128> {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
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

/// A float as `strtod` reads it, but a hexadecimal one needs an exponent.
fn float_value(text: &str, base_type: BaseType) -> Option<Value> {
    let text = text.trim_start_matches([' ', '\t', '\n', '\r', '\x0B', '\x0C']);
    let digits = text.strip_prefix(['+', '-']).unwrap_or(text);
    if digits.starts_with(['+', '-']) {
        return None;
    }
    let is_hex = digits.starts_with("0x") || digits.starts_with("0X");
    let value = if is_hex {
        let (mantissa, exponent) = digits[2..].split_once(['p', 'P'])?;
        let power = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
        let is_mantissa = |byte: u8| byte.is_ascii_hexdigit() || byte == b'.';
        let has_digit = mantissa.bytes().any(|byte| byte.is_ascii_hexdigit());
        if !has_digit || !mantissa.bytes().all(is_mantissa) || power.is_empty() {
            return None;
        }
        float_constant(text)?
    } else if base_type == BaseType::BASE_TYPE_FLOAT {
        // Not by way of a double, which would round twice.
        f64::from(text.parse::<f32>().ok()?)
    } else {
        text.parse().ok()?
    };
    Some(if value.is_nan() {
        "nan".into()
    } else if value.is_infinite() {
        if value > 0.0 { "inf" } else { "-inf" }.into()
    } else {
        value.into()
    })
}

fn limits(base_type: BaseType) -> (i128, i128) {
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
fn type_name(base_type: BaseType) -> &'static str {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::compile_single;

    const SCHEMA: &str = "
        enum Color : ubyte (bit_flags) { Red, Green }
        table A { a:int; }
        table B { b:int; }
        union U { A, B }
        table Root { i:byte; f:float; c:Color; u:U; v:U; list:[int]; }
        root_type Root;";

    fn read(text: &str, options: &TypedJsonOptions) -> Result<TypedJson, String> {
        let schema = compile_single(SCHEMA).unwrap().schema;
        read_typed_json(text.as_bytes(), &schema, schema.root_table_index, options)
    }

    fn value(text: &str) -> Value {
        read(text, &TypedJsonOptions::default()).unwrap().value
    }

    fn error(text: &str) -> String {
        read(text, &TypedJsonOptions::default()).unwrap_err()
    }

    #[test]
    fn scalars_are_read_by_their_type() {
        // Arrange
        let text = r#"{ i: "-0x10", f: cos(rad(180)), c: "Red Green", list: [1, 2,] }"#;

        // Act
        let value = value(text);

        // Assert
        let expected = json!({ "i": -16, "f": -1.0, "c": 3, "list": [1, 2] });
        assert_eq!(value, expected);
    }

    #[test]
    fn values_that_do_not_fit_are_errors() {
        // Arrange
        let cases = [
            ("{ i: 128 }", "constant does not fit"),
            ("{ i: 1.0 }", "Cannot assign token"),
            ("{ f: 0x1 }", "exponent suffix"),
            ("{ c: Blue }", "unknown enum value"),
            ("{ x: 1 }", "unknown field"),
            ("{ i: 1, i: 2 }", "more than once"),
            ("{ u: { a: 1 }, i: 1 }", "missing type field"),
            ("{} {}", "expecting: end of file"),
        ];

        // Act
        let errors = cases.map(|(text, _)| error(text));

        // Assert
        for (error, (text, expected)) in errors.iter().zip(cases) {
            assert!(error.contains(expected), "{text}: {error}");
        }
    }

    #[test]
    fn the_type_of_a_union_may_follow_its_value() {
        // Arrange
        let text = "{ u: { b: 1 }, u_type: B }";

        // Act
        let value = value(text);

        // Assert
        assert_eq!(value, json!({ "u": { "b": 1 }, "u_type": 2 }));
    }

    #[test]
    fn a_union_without_a_type_takes_that_of_the_same_union() {
        // Arrange
        let texts = [
            "{ u_type: A, u: { a: 1 }, v: { a: 2 } }",
            "{ u_type: A, u: { a: 1 }, v: { b: 2 }, v_type: B }",
        ];

        // Act
        let types = texts.map(|text| value(text)["v_type"].clone());

        // Assert
        assert_eq!(types, [json!(1), json!(2)]);
    }

    #[test]
    fn protobuf_text_needs_no_commas() {
        // Arrange
        let options = TypedJsonOptions {
            protobuf_ascii: true,
            ..TypedJsonOptions::default()
        };

        // Act
        let json = read("{ i: 1 list [ 1 2 ] u_type: A u { a: 3 } }", &options).unwrap();

        // Assert
        let expected = json!({ "i": 1, "list": [1, 2], "u_type": 1, "u": { "a": 3 } });
        assert_eq!(json.value, expected);
    }

    #[test]
    fn the_length_ends_at_the_object() {
        // Arrange
        let options = TypedJsonOptions {
            ignore_trailing_text: true,
            ..TypedJsonOptions::default()
        };

        // Act
        let json = read(" { i: 1 } more", &options).unwrap();

        // Assert
        assert_eq!(json.length, 9);
    }
}
