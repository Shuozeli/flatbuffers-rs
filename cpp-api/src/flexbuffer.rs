//! Adds JSON to a `flexbuffers::Builder` of the caller.

use std::ffi::c_void;

use flatc_rs_compiler::flexbuffers::{FlexBufferError, JsonBuilder};

use crate::ffi::Bytes;

/// The methods of a `flexbuffers::Builder`.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Methods {
    context: *mut c_void,
    null: unsafe extern "C" fn(*mut c_void),
    boolean: unsafe extern "C" fn(*mut c_void, bool),
    integer: unsafe extern "C" fn(*mut c_void, i64),
    number: unsafe extern "C" fn(*mut c_void, f64),
    /// These need a zero byte after the text, which is not a part of it.
    string: unsafe extern "C" fn(*mut c_void, Bytes),
    key: unsafe extern "C" fn(*mut c_void, Bytes),
    start: unsafe extern "C" fn(*mut c_void) -> usize,
    end_vector: unsafe extern "C" fn(*mut c_void, usize),
    /// Returns whether all keys are different.
    end_map: unsafe extern "C" fn(*mut c_void, usize) -> bool,
}

pub struct FlexBuilder {
    methods: Methods,
    text: Vec<u8>,
}

impl FlexBuilder {
    /// # Safety
    ///
    /// `methods` must be those of the glue, with a builder that stays valid
    /// during the use of the result.
    pub unsafe fn new(methods: Methods) -> Self {
        Self {
            methods,
            text: Vec::new(),
        }
    }

    /// `text` with a zero byte after it.
    fn terminated(&mut self, text: &[u8]) -> Bytes {
        self.text.clear();
        self.text.extend(text);
        self.text.push(0);
        self.text[..text.len()].into()
    }
}

impl JsonBuilder for FlexBuilder {
    fn null(&mut self) {
        // SAFETY: as promised to `new`. This is so for all methods.
        unsafe { (self.methods.null)(self.methods.context) };
    }

    fn bool(&mut self, value: bool) {
        // SAFETY: see `null`.
        unsafe { (self.methods.boolean)(self.methods.context, value) };
    }

    fn int(&mut self, value: i64) {
        // SAFETY: see `null`.
        unsafe { (self.methods.integer)(self.methods.context, value) };
    }

    fn double(&mut self, value: f64) {
        // SAFETY: see `null`.
        unsafe { (self.methods.number)(self.methods.context, value) };
    }

    fn string(&mut self, text: &[u8]) {
        let text = self.terminated(text);
        // SAFETY: see `null`.
        unsafe { (self.methods.string)(self.methods.context, text) };
    }

    fn key(&mut self, key: &[u8]) {
        let key = self.terminated(key);
        // SAFETY: see `null`.
        unsafe { (self.methods.key)(self.methods.context, key) };
    }

    fn start(&self) -> usize {
        // SAFETY: see `null`.
        unsafe { (self.methods.start)(self.methods.context) }
    }

    fn end_vector(&mut self, start: usize) -> Result<(), FlexBufferError> {
        // SAFETY: see `null`; `start` is from `start`.
        unsafe { (self.methods.end_vector)(self.methods.context, start) };
        Ok(())
    }

    fn end_map(&mut self, start: usize) -> Result<(), FlexBufferError> {
        // SAFETY: see `end_vector`.
        if unsafe { (self.methods.end_map)(self.methods.context, start) } {
            Ok(())
        } else {
            Err(FlexBufferError::Build("FlexBuffers map has duplicate keys"))
        }
    }
}
