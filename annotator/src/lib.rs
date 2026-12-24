mod binary_walker;
mod formatter;
pub mod region;
mod sections;

pub use binary_walker::BinaryWalker;
pub use region::{AnnotatedRegion, RegionType, WalkError};

pub use flatc_rs_schema::resolved::ResolvedSchema;

/// Walk a FlatBuffers binary using a Schema and root type name.
///
/// Fails for a schema with 64-bit offsets or with a union that has an
/// underlying type. [`annotate_binary`] supports both.
pub fn walk_binary(
    binary: &[u8],
    schema: &ResolvedSchema,
    root_type_name: &str,
) -> Result<Vec<AnnotatedRegion>, WalkError> {
    schema.validate()?;
    schema.require_32_bit_offsets()?;
    schema.require_ubyte_unions()?;
    let walker = BinaryWalker::new(binary, schema);
    walker.walk(root_type_name)
}

/// Options of [`annotate_binary`].
#[derive(Debug, Clone, Copy, Default)]
pub struct AnnotateOptions {
    /// The buffer starts with its size.
    pub size_prefixed: bool,
    /// Show only the first and the last element of a vector.
    pub sparse_vectors: bool,
}

/// Annotate a FlatBuffers binary as the `.afb` text of `flatc --annotate`.
///
/// A corrupt binary is annotated too, with a message at every place that is
/// wrong. The names of the files are only written in the header.
pub fn annotate_binary(
    binary: &[u8],
    schema: &ResolvedSchema,
    root_type_name: &str,
    schema_file: &str,
    binary_file: &str,
    options: AnnotateOptions,
) -> Result<String, WalkError> {
    schema.validate()?;
    let root = binary_walker::find_object_index(&schema.build_object_index(), root_type_name)?;
    let sections = sections::annotate(binary, schema, root, options.size_prefixed)?;
    Ok(formatter::format_afb(
        binary,
        &sections,
        schema_file,
        binary_file,
        options.sparse_vectors,
    ))
}
