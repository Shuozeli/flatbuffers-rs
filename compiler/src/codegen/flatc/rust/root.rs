//! Functions for the root table.

use super::super::model::StructDef;
use super::Generator;
use crate::codegen::type_map::rust_string_literal;

impl Generator<'_> {
    pub(super) fn gen_root_table_functions(&mut self, def: &StructDef) {
        let idl = self.idl;
        self.code.set("STRUCT_TY", self.namer.type_(def));
        self.code.set("STRUCT_FN", self.namer.function(def));
        self.code.set("STRUCT_CONST", self.namer.constant(def));
        self.code.add_lines(
            r#"

/// Verifies that a buffer of bytes contains a `{{STRUCT_TY}}`
/// and returns it.
/// Note that verification is still experimental and may not
/// catch every error, or be maximally performant. For the
/// previous, unchecked, behavior use
/// `root_as_{{STRUCT_FN}}_unchecked`.
#[inline]
pub fn root_as_{{STRUCT_FN}}(buf: &[u8]) -> Result<{{STRUCT_TY}}<'_>, ::flatbuffers::InvalidFlatbuffer> {
    ::flatbuffers::root::<{{STRUCT_TY}}>(buf)
}

/// Verifies that a buffer of bytes contains a size prefixed
/// `{{STRUCT_TY}}` and returns it.
/// Note that verification is still experimental and may not
/// catch every error, or be maximally performant. For the
/// previous, unchecked, behavior use
/// `size_prefixed_root_as_{{STRUCT_FN}}_unchecked`.
#[inline]
pub fn size_prefixed_root_as_{{STRUCT_FN}}(buf: &[u8]) -> Result<{{STRUCT_TY}}<'_>, ::flatbuffers::InvalidFlatbuffer> {
    ::flatbuffers::size_prefixed_root::<{{STRUCT_TY}}>(buf)
}

/// Verifies, with the given options, that a buffer of bytes
/// contains a `{{STRUCT_TY}}` and returns it.
/// Note that verification is still experimental and may not
/// catch every error, or be maximally performant. For the
/// previous, unchecked, behavior use
/// `root_as_{{STRUCT_FN}}_unchecked`.
#[inline]
pub fn root_as_{{STRUCT_FN}}_with_opts<'b, 'o>(
    opts: &'o ::flatbuffers::VerifierOptions,
    buf: &'b [u8],
) -> Result<{{STRUCT_TY}}<'b>, ::flatbuffers::InvalidFlatbuffer> {
    ::flatbuffers::root_with_opts::<{{STRUCT_TY}}<'b>>(opts, buf)
}

/// Verifies, with the given verifier options, that a buffer of
/// bytes contains a size prefixed `{{STRUCT_TY}}` and returns
/// it. Note that verification is still experimental and may not
/// catch every error, or be maximally performant. For the
/// previous, unchecked, behavior use
/// `root_as_{{STRUCT_FN}}_unchecked`.
#[inline]
pub fn size_prefixed_root_as_{{STRUCT_FN}}_with_opts<'b, 'o>(
    opts: &'o ::flatbuffers::VerifierOptions,
    buf: &'b [u8],
) -> Result<{{STRUCT_TY}}<'b>, ::flatbuffers::InvalidFlatbuffer> {
    ::flatbuffers::size_prefixed_root_with_opts::<{{STRUCT_TY}}<'b>>(opts, buf)
}

/// Assumes, without verification, that a buffer of bytes contains a {{STRUCT_TY}} and returns it.
/// # Safety
/// Callers must trust the given bytes do indeed contain a valid `{{STRUCT_TY}}`.
#[inline]
pub unsafe fn root_as_{{STRUCT_FN}}_unchecked(buf: &[u8]) -> {{STRUCT_TY}}<'_> {
    unsafe { ::flatbuffers::root_unchecked::<{{STRUCT_TY}}>(buf) }
}

/// Assumes, without verification, that a buffer of bytes contains a size prefixed {{STRUCT_TY}} and returns it.
/// # Safety
/// Callers must trust the given bytes do indeed contain a valid size prefixed `{{STRUCT_TY}}`.
#[inline]
pub unsafe fn size_prefixed_root_as_{{STRUCT_FN}}_unchecked(buf: &[u8]) -> {{STRUCT_TY}}<'_> {
    unsafe { ::flatbuffers::size_prefixed_root_unchecked::<{{STRUCT_TY}}>(buf) }
}

"#,
        );
        let identifier = &idl.file_identifier;
        if !identifier.is_empty() {
            self.code.set("LITERAL", rust_string_literal(identifier));
            self.code.add_lines(
                r#"
pub const {{STRUCT_CONST}}_IDENTIFIER: &str = {{LITERAL}};

#[inline]
pub fn {{STRUCT_FN}}_buffer_has_identifier(buf: &[u8]) -> bool {
    ::flatbuffers::buffer_has_identifier(buf, {{STRUCT_CONST}}_IDENTIFIER, false)
}

#[inline]
pub fn {{STRUCT_FN}}_size_prefixed_buffer_has_identifier(buf: &[u8]) -> bool {
    ::flatbuffers::buffer_has_identifier(buf, {{STRUCT_CONST}}_IDENTIFIER, true)
}

"#,
            );
        }
        if !idl.file_extension.is_empty() {
            let literal = rust_string_literal(&idl.file_extension);
            self.code.set("LITERAL", literal);
            self.code
                .add("pub const {{STRUCT_CONST}}_EXTENSION: &str = {{LITERAL}};");
            self.code.add("");
        }
        let argument = if identifier.is_empty() {
            "None".to_string()
        } else {
            format!("Some({}_IDENTIFIER)", self.code.get("STRUCT_CONST"))
        };
        self.code.set("IDENTIFIER", argument);
        self.code.add_lines(
            r#"
#[inline]
pub fn finish_{{STRUCT_FN}}_buffer<'a, 'b, A: ::flatbuffers::Allocator + 'a>(
    fbb: &'b mut ::flatbuffers::FlatBufferBuilder<'a, A>,
    root: ::flatbuffers::WIPOffset<{{STRUCT_TY}}<'a>>
) {
    fbb.finish(root, {{IDENTIFIER}});
}

#[inline]
pub fn finish_size_prefixed_{{STRUCT_FN}}_buffer<'a, 'b, A: ::flatbuffers::Allocator + 'a>(
    fbb: &'b mut ::flatbuffers::FlatBufferBuilder<'a, A>,
    root: ::flatbuffers::WIPOffset<{{STRUCT_TY}}<'a>>
) {
    fbb.finish_size_prefixed(root, {{IDENTIFIER}});
}
"#,
        );
    }
}
