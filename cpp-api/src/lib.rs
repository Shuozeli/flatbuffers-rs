//! The library part of FlatBuffers' C++ API on top of this compiler: the
//! `Parser` class, `GenText`, the functions of `reflection.h` and `util.h`, and
//! the conversion of `.proto` files.
//!
//! This crate has the C interface. The C++ side is in `include` and `cpp`: a
//! header `flatbuffers/idl.h` instead of the official one, and the functions
//! that the other official headers declare. `docs/cpp-api.md` says how to use
//! it. The crate is empty on systems other than Unix.
//!
//! # Safety
//!
//! All functions are only for the C++ glue, which keeps to `cpp/flatc_rs.h`:
//!
//! - every pointer is valid for the type that it has, during the call;
//! - `Bytes`, `Sink` and `Builder` are valid during the call;
//! - tables, structs and schemas that are only given by their address are
//!   valid. C++ code has to verify those that it does not trust, as with the
//!   official library.

// File names are bytes here, as in C++ on Unix.
#![cfg(unix)]
#![deny(unsafe_op_in_unsafe_fn)]

mod definitions;
mod ffi;
mod files;
mod flexbuffer;
mod languages;
mod messages;
mod parser;
mod raw_table;
mod reflection;
mod text;

use std::ffi::{c_char, c_void};

use flatc_rs_compiler::flexbuffers::read_json;
use flatc_rs_compiler::reflection::reflection::BaseType;

use crate::definitions::DefinitionVisitor;
use crate::ffi::{list_element, path, Bytes, Options, Sink};
use crate::flexbuffer::FlexBuilder;
use crate::parser::{Parsed, Parser, Source};
use crate::raw_table::RawTable;
use crate::reflection::{Builder, Object, Schema, VectorSize, Verifier};

// ---------------------------------------------------------------------------
// Parser
// ---------------------------------------------------------------------------

#[no_mangle]
pub extern "C" fn flatc_rs_parser_new() -> *mut Parser {
    Box::into_raw(Box::default())
}

/// # Safety
///
/// See the crate. `parser` is null or from `flatc_rs_parser_new`, and is not
/// used afterwards.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_parser_free(parser: *mut Parser) {
    if !parser.is_null() {
        // SAFETY: as promised by the caller.
        drop(unsafe { Box::from_raw(parser) });
    }
}

/// Where the results of a parser go.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct ParseSinks {
    messages: Sink,
    buffer: Sink,
    /// Set to the number of bytes that were used.
    length: *mut usize,
}

impl ParseSinks {
    /// # Safety
    ///
    /// `length` must be valid.
    unsafe fn write(self, parsed: &Parsed) -> bool {
        self.messages.write(&parsed.messages);
        self.buffer.write(&parsed.buffer);
        // SAFETY: as promised by the caller.
        unsafe { *self.length = parsed.length };
        parsed.is_ok
    }
}

/// # Safety
///
/// See the crate. `include_paths` is null or a list that ends with a null
/// pointer.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_parse(
    parser: *mut Parser,
    text: Bytes,
    include_paths: *const *const c_char,
    file_name: *const c_char,
    options: *const Options,
    sinks: ParseSinks,
) -> bool {
    // SAFETY: as promised by the caller.
    unsafe {
        let source = Source {
            text: text.get(),
            path: path(file_name),
            include_path: &|index| list_element(include_paths, index),
        };
        sinks.write(&(*parser).parse(&source, &*options))
    }
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_parse_json(
    parser: *const Parser,
    text: Bytes,
    options: *const Options,
    sinks: ParseSinks,
) -> bool {
    // SAFETY: as promised by the caller.
    unsafe { sinks.write(&(*parser).parse_json(text.get(), &*options)) }
}

/// Write `Ok` to `output` or `Err` to `error`.
fn write_result(
    result: Result<impl AsRef<[u8]>, impl ToString>,
    output: Sink,
    error: Sink,
) -> bool {
    match &result {
        Ok(value) => output.write(value),
        Err(message) => error.write(message.to_string()),
    }
    result.is_ok()
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_parse_flexbuffer(
    text: Bytes,
    options: *const Options,
    builder: flexbuffer::Methods,
    error: Sink,
) -> bool {
    // SAFETY: as promised by the caller.
    let (text, options, mut builder) =
        unsafe { (text.get(), &*options, FlexBuilder::new(builder)) };
    let result = read_json(
        text,
        options.strict_json,
        options.allow_non_utf8,
        &mut builder,
    );
    if let Err(message) = &result {
        error.write(message.to_string());
    }
    result.is_ok()
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_deserialize(
    parser: *mut Parser,
    schema: Bytes,
    error: Sink,
) -> bool {
    // SAFETY: as promised by the caller.
    let result = unsafe { (*parser).deserialize(schema.get()) };
    if let Err(message) = &result {
        error.write(message);
    }
    result.is_ok()
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_serialize(
    parser: *const Parser,
    options: *const Options,
    output: Sink,
    error: Sink,
) -> bool {
    // SAFETY: as promised by the caller.
    let schema = unsafe { (*parser).serialize(&*options) };
    write_result(schema, output, error)
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_conform_to(
    parser: *const Parser,
    base: *const Parser,
    error: Sink,
) {
    // SAFETY: as promised by the caller.
    error.write(unsafe { (*parser).conform_to(&*base) });
}

/// Write the `.fbs` file for what was read in proto mode.
///
/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_proto_schema(
    parser: *const Parser,
    name: Bytes,
    options: *const Options,
    output: Sink,
    messages: Sink,
) -> bool {
    // SAFETY: as promised by the caller.
    let (parser, name, options) = unsafe { (&*parser, name.get(), &*options) };
    let result = parser.proto_schema(&String::from_utf8_lossy(name), options);
    if let Ok(converted) = &result {
        messages.write(converted.warnings.join("\n"));
    }
    write_result(result.map(|converted| converted.schema), output, messages)
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_visit_definitions(
    parser: *const Parser,
    visitor: DefinitionVisitor,
) {
    // SAFETY: as promised by the caller.
    unsafe {
        if let Some(proto) = (*parser).proto() {
            visitor.visit_proto(proto);
        } else if let Some(schema) = (*parser).schema() {
            visitor.visit_schema(schema);
        }
    }
}

#[no_mangle]
pub extern "C" fn flatc_rs_support_optional_scalars(languages: u64) -> bool {
    languages::support_optional_scalars(languages)
}

/// Write the JSON for a table. It has the type `name`, or the root type if that
/// is null.
///
/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_table_text(
    parser: *const Parser,
    table: *const u8,
    name: *const Bytes,
    options: *const Options,
    output: Sink,
    error: Sink,
) -> bool {
    // SAFETY: as promised by the caller.
    let (schema, name) = unsafe { ((*parser).schema(), name.as_ref().map(|name| name.get())) };
    let object = schema.and_then(|schema| {
        let Some(name) = name else {
            return schema.root_table_index;
        };
        let mut objects = schema.objects.iter();
        objects.position(|object| object.fully_qualified_name().as_bytes() == name)
    });
    let result = match (schema, object) {
        // SAFETY: as promised by the caller.
        (Some(schema), Some(object)) => unsafe {
            text::object_text(table, schema, object, &*options)
        },
        _ => Err("unknown struct".to_string()),
    };
    write_result(result, output, error)
}

// ---------------------------------------------------------------------------
// Reflection
// ---------------------------------------------------------------------------

/// # Safety
///
/// `schema` must be the address of a valid binary schema.
unsafe fn schema_at(schema: *const u8) -> Schema {
    // SAFETY: as promised by the caller.
    Schema(unsafe { RawTable::new(schema) })
}

/// # Safety
///
/// `object` must be null or the address of an object in a valid binary schema.
unsafe fn object_at(object: *const u8) -> Option<Object> {
    // SAFETY: as promised by the caller.
    (!object.is_null()).then(|| Object(unsafe { RawTable::new(object) }))
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_get_integer(base_type: i8, data: *const u8) -> i64 {
    // SAFETY: as promised by the caller.
    unsafe { reflection::get_integer(BaseType(base_type), data) }
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_get_float(base_type: i8, data: *const u8) -> f64 {
    // SAFETY: as promised by the caller.
    unsafe { reflection::get_float(BaseType(base_type), data) }
}

/// # Safety
///
/// See the crate. `schema` may be null.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_get_text(
    base_type: i8,
    data: *const u8,
    schema: *const u8,
    index: i32,
    output: Sink,
) {
    // SAFETY: as promised by the caller.
    unsafe {
        let schema = (!schema.is_null()).then(|| schema_at(schema));
        output.write(reflection::get_text(
            BaseType(base_type),
            data,
            schema,
            index,
        ));
    }
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_set_integer(base_type: i8, data: *mut u8, value: i64) {
    // SAFETY: as promised by the caller.
    unsafe { reflection::set_integer(BaseType(base_type), data, value) };
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_set_float(base_type: i8, data: *mut u8, value: f64) {
    // SAFETY: as promised by the caller.
    unsafe { reflection::set_float(BaseType(base_type), data, value) };
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_set_text(base_type: i8, data: *mut u8, text: Bytes) {
    // SAFETY: as promised by the caller.
    unsafe { reflection::set_text(BaseType(base_type), data, text.get()) };
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_visit_fields(
    object: *const u8,
    reverse: bool,
    context: *mut c_void,
    visit: unsafe extern "C" fn(*mut c_void, *const u8),
) {
    // SAFETY: as promised by the caller.
    unsafe {
        let object = Object(RawTable::new(object));
        reflection::fields_by_id(object, reverse, |field| visit(context, field));
    }
}

/// Write the buffer in which the string at `string` is replaced by `text`.
///
/// # Safety
///
/// See the crate. `root` may be null.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_set_string(
    schema: *const u8,
    root: *const u8,
    buffer: Bytes,
    string: usize,
    text: Bytes,
    output: Sink,
) {
    // SAFETY: as promised by the caller.
    unsafe {
        let mut buffer = buffer.get().to_vec();
        let (schema, root) = (schema_at(schema), object_at(root));
        reflection::set_string(schema, root, &mut buffer, string, text.get());
        output.write(buffer);
    }
}

/// Write the buffer in which a vector has `length` elements. Returns where new
/// ones start.
///
/// # Safety
///
/// See the crate. `root` may be null.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_resize_vector(
    schema: *const u8,
    root: *const u8,
    buffer: Bytes,
    vector: VectorSize,
    length: u32,
    output: Sink,
) -> usize {
    // SAFETY: as promised by the caller.
    unsafe {
        let mut buffer = buffer.get().to_vec();
        let (schema, root) = (schema_at(schema), object_at(root));
        let end = reflection::resize_vector(schema, root, &mut buffer, &vector, length);
        output.write(buffer);
        end
    }
}

/// Write `buffer` with `other` after it. Returns where its root table is, or 0
/// if it has none.
///
/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_add_buffer(buffer: Bytes, other: Bytes, output: Sink) -> usize {
    // SAFETY: as promised by the caller.
    let (mut buffer, other) = unsafe { (buffer.get().to_vec(), other.get()) };
    let position = reflection::add_buffer(&mut buffer, other);
    if position.is_some() {
        output.write(buffer);
    }
    position.unwrap_or(0)
}

/// Copy a table or struct into a builder, and return its offset there.
///
/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_copy_table(
    builder: Builder,
    schema: *const u8,
    object: *const u8,
    table: *const u8,
) -> u32 {
    // SAFETY: as promised by the caller.
    unsafe {
        let object = Object(RawTable::new(object));
        builder.copy_object(schema_at(schema), object, table)
    }
}

/// Whether the buffer has a valid table at the offset at `start`.
///
/// # Safety
///
/// See the crate. The content of `buffer` may be anything.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_verify(
    schema: *const u8,
    root: *const u8,
    buffer: Bytes,
    start: usize,
    max_depth: u32,
    max_tables: u32,
) -> bool {
    // SAFETY: as promised by the caller.
    unsafe {
        let mut verifier = Verifier::new(schema_at(schema), buffer.get(), max_depth, max_tables);
        verifier.verify(Object(RawTable::new(root)), start)
    }
}

// ---------------------------------------------------------------------------
// Files, paths and names
// ---------------------------------------------------------------------------

/// The functions that make a path or name out of one or two others.
#[repr(i32)]
#[derive(Clone, Copy)]
pub enum PathOperation {
    StripExtension = 0,
    Extension = 1,
    FileName = 2,
    Directory = 3,
    Join = 4,
    Posix = 5,
    Absolute = 6,
    RelativeToRoot = 7,
    StripQuotes = 8,
    StripPrefix = 9,
}

/// # Safety
///
/// See the crate. `second` is only used by `Join`, `RelativeToRoot` and
/// `StripPrefix`.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_path(
    operation: PathOperation,
    first: Bytes,
    second: Bytes,
    output: Sink,
) {
    // SAFETY: as promised by the caller.
    let (first, second) = unsafe { (first.get(), second.get()) };
    match operation {
        PathOperation::StripExtension => output.write(files::strip_extension(first)),
        PathOperation::Extension => output.write(files::extension(first)),
        PathOperation::FileName => output.write(files::file_name(first)),
        PathOperation::Directory => output.write(files::directory(first)),
        PathOperation::Join => output.write(files::join(first, second)),
        PathOperation::Posix => output.write(files::posix(first)),
        PathOperation::Absolute => output.write(files::absolute(first)),
        PathOperation::RelativeToRoot => output.write(files::relative_to_root(first, second)),
        PathOperation::StripQuotes => output.write(files::strip_quotes(first)),
        PathOperation::StripPrefix => output.write(first.strip_prefix(second).unwrap_or(first)),
    }
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_convert_case(
    name: Bytes,
    output_case: i32,
    input_case: i32,
    output: Sink,
) {
    let [output_case, input_case] = [output_case, input_case].map(files::Case::from_number);
    // SAFETY: as promised by the caller.
    let name = unsafe { name.get() };
    output.write(files::convert_case(name, output_case, input_case));
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_load_file(path: Bytes, output: Sink) -> bool {
    // SAFETY: as promised by the caller.
    let content = files::load(unsafe { path.get() });
    content.map(|content| output.write(content)).is_some()
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_save_file(path: Bytes, content: Bytes) -> bool {
    // SAFETY: as promised by the caller.
    unsafe { files::save(path.get(), content.get()) }
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_file_exists(path: Bytes) -> bool {
    // SAFETY: as promised by the caller.
    files::exists(unsafe { path.get() })
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_is_directory(path: Bytes) -> bool {
    // SAFETY: as promised by the caller.
    files::is_directory(unsafe { path.get() })
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_create_directories(path: Bytes) {
    // SAFETY: as promised by the caller.
    files::create_directories(unsafe { path.get() });
}

/// # Safety
///
/// See the crate.
#[no_mangle]
pub unsafe extern "C" fn flatc_rs_environment_variable(name: Bytes, output: Sink) -> bool {
    // SAFETY: as promised by the caller.
    let value = files::environment_variable(unsafe { name.get() });
    value.map(|value| output.write(value)).is_some()
}
