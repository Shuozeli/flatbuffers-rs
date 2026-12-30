//! The FlatBuffers schema compiler as a library: a port of `flatc` in pure Rust.
//!
//! - [`build`] generates Rust code from a Cargo build script.
//! - [`compile()`], [`compile_inputs`] and [`compile_single`] parse and check schemas.
//! - [`codegen`] generates code for every language of the official compiler.
//! - [`json`], [`bfbs`] and [`flexbuffers`] convert data and schemas.
//! - [`runtime`] is for code generated with `--rust-pluggable-buffer`. Such a
//!   program needs only the feature `runtime`, without the default features.
//!
//! The command line program `flatc` is in the crate `flatc-rs`.

#[cfg(feature = "compiler")]
pub mod analyzer;
#[cfg(feature = "compiler")]
pub mod annotator;
#[cfg(feature = "compiler")]
pub mod bfbs;
#[cfg(feature = "compiler")]
mod bfbs_writer;
#[cfg(feature = "compiler")]
pub mod build;
#[cfg(feature = "compiler")]
pub mod codegen;
#[cfg(feature = "compiler")]
pub mod compiler;
#[cfg(feature = "compiler")]
pub mod conform;
#[cfg(feature = "compiler")]
pub mod error;
#[cfg(feature = "compiler")]
mod flat_builder;
#[cfg(feature = "compiler")]
pub mod flexbuffers;
#[cfg(feature = "compiler")]
mod idl_lexer;
#[cfg(feature = "compiler")]
mod idl_number;
#[cfg(feature = "compiler")]
pub mod json;
#[cfg(feature = "compiler")]
pub mod lint;
#[cfg(feature = "compiler")]
pub mod make_rule;
#[cfg(feature = "compiler")]
pub mod parser;
#[cfg(feature = "compiler")]
pub mod proto;
#[cfg(feature = "compiler")]
// Generated from reflection.fbs by the FlatBuffers compiler (C++ flatc).
// Lint suppressions are needed because the generated code doesn't follow Rust conventions.
#[allow(
    unused_imports,
    dead_code,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    unused_variables,
    unused_mut,
    deprecated,
    elided_lifetimes_in_paths,
    mismatched_lifetime_syntaxes,
    clippy::duplicated_attributes,
    clippy::extra_unused_lifetimes,
    clippy::missing_safety_doc,
    clippy::module_inception,
    clippy::wrong_self_convention
)]
pub mod reflection;
#[cfg(feature = "compiler")]
mod resolver;
#[cfg(feature = "runtime")]
pub mod runtime;
#[cfg(feature = "compiler")]
pub mod schema;
#[cfg(feature = "compiler")]
pub mod session;
#[cfg(feature = "compiler")]
pub mod struct_layout;

#[cfg(feature = "compiler")]
pub use analyzer::{analyze, check_private_leak};
#[cfg(feature = "compiler")]
pub use codegen::{
    generate_java, generate_kotlin, generate_rust, generate_swift, generate_typescript,
    CodeGenError,
};
#[cfg(feature = "compiler")]
pub use compiler::{
    compile, compile_inputs, compile_single, compile_virtual, CompilationResult, CompilerError,
    CompilerOptions, InputCompilationResult, VirtualFile,
};
#[cfg(feature = "compiler")]
pub use error::AnalyzeError;
#[cfg(feature = "compiler")]
pub use schema::resolved::ResolvedSchema;
