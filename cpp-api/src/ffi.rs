//! The types of the C interface. `cpp/flatc_rs.h` declares the same ones.

use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// Bytes that belong to the caller.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Bytes {
    data: *const u8,
    size: usize,
}

impl Bytes {
    /// # Safety
    ///
    /// `data` must be valid for `size` bytes during `'a`, unless `size` is 0.
    pub unsafe fn get<'a>(self) -> &'a [u8] {
        if self.size == 0 {
            return &[];
        }
        // SAFETY: as promised by the caller.
        unsafe { std::slice::from_raw_parts(self.data, self.size) }
    }
}

impl From<&[u8]> for Bytes {
    fn from(bytes: &[u8]) -> Self {
        Self {
            data: bytes.as_ptr(),
            size: bytes.len(),
        }
    }
}

/// Takes a result, such as a `std::string`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sink {
    context: *mut c_void,
    write: unsafe extern "C" fn(*mut c_void, Bytes),
}

impl Sink {
    /// Replace what the sink holds by `bytes`.
    pub fn write(self, bytes: impl AsRef<[u8]>) {
        let bytes = Bytes::from(bytes.as_ref());
        // SAFETY: the glue makes sinks only for objects that outlive the call,
        // and copies the bytes.
        unsafe { (self.write)(self.context, bytes) };
    }
}

/// The members of `IDLOptions`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Options {
    pub proto_namespace_suffix: Bytes,
    pub lang_to_generate: u64,
    pub indent_step: i32,
    pub proto_id_gap_action: i32,
    pub strict_json: bool,
    pub output_default_scalars_in_json: bool,
    pub output_enum_identifiers: bool,
    pub natural_utf8: bool,
    pub allow_non_utf8: bool,
    pub skip_unexpected_fields_in_json: bool,
    pub protobuf_ascii_alike: bool,
    pub no_warnings: bool,
    pub warnings_as_errors: bool,
    pub no_leak_private_annotations: bool,
    pub require_json_eof: bool,
    pub require_explicit_ids: bool,
    pub json_nested_legacy_flatbuffers: bool,
    pub force_defaults: bool,
    pub size_prefixed: bool,
    pub proto_mode: bool,
    pub proto_oneof_union: bool,
    pub keep_prefix: bool,
    pub keep_proto_id: bool,
    pub include_dependence_headers: bool,
    pub binary_schema_comments: bool,
    pub binary_schema_builtins: bool,
}

/// # Safety
///
/// `text` must be null or a C string that is valid during `'a`.
pub unsafe fn path<'a>(text: *const c_char) -> Option<&'a Path> {
    if text.is_null() {
        return None;
    }
    // SAFETY: as promised by the caller.
    let text = unsafe { CStr::from_ptr(text) };
    Some(Path::new(OsStr::from_bytes(text.to_bytes())))
}

/// The element `index` of a list of paths that ends with a null pointer. All
/// elements before it were found to be paths.
///
/// # Safety
///
/// `paths` must be null, or valid up to `index` with C strings.
pub unsafe fn list_element(paths: *const *const c_char, index: usize) -> Option<PathBuf> {
    if paths.is_null() {
        return None;
    }
    // SAFETY: as promised by the caller.
    unsafe { path(*paths.add(index)) }.map(Path::to_path_buf)
}
