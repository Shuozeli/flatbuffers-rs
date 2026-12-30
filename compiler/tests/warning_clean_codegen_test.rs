//! Downstream warning contracts for Rust generated for pluggable buffers. The
//! output without that option is upstream's, warnings included.

use flatc_rs_compiler::{
    analyze,
    codegen::{generate_rust, CodeGenOptions},
    parser::FbsParser,
};
use std::fs;
use std::process::Command;

#[test]
fn generated_rust_compiles_with_warnings_denied() {
    // Arrange
    let source = r#"
namespace warning.clean;

table TextPayload {
  value: string;
}

table EmptyPayload {
}

union Payload {
  TextPayload
}

table MobileEvent {
  old_id: string (deprecated);
  old_payload: Payload (deprecated);
  count: int;
}

root_type MobileEvent;
"#;
    let parsed = FbsParser::new(source)
        .with_file_name("mobile_event.fbs".to_string())
        .parse()
        .expect("parse warning-clean fixture");
    let schema = analyze(parsed).expect("analyze warning-clean fixture");
    let generated = generate_rust(
        &schema,
        &CodeGenOptions {
            gen_object_api: true,
            rust_serialize: true,
            rust_pluggable_buffer: true,
            ..CodeGenOptions::default()
        },
    )
    .expect("generate Object API and serde Rust");
    let project = tempfile::tempdir().expect("create downstream project");
    fs::create_dir(project.path().join("src")).expect("create downstream src");
    fs::write(
        project.path().join("Cargo.toml"),
        format!(
            r#"[package]
name = "warning-clean-deprecated-codegen"
version = "0.0.0"
edition = "2021"

[dependencies]
flatbuffers = {{ version = "26.12.11", features = ["serialize"] }}
flatc-rs-compiler = {{ path = {:?}, default-features = false, features = ["runtime"] }}
serde = {{ version = "1", features = ["derive"] }}
"#,
            env!("CARGO_MANIFEST_DIR")
        ),
    )
    .expect("write downstream manifest");
    fs::write(
        project.path().join("src/lib.rs"),
        "#![deny(warnings)]\ninclude!(\"generated.rs\");\n",
    )
    .expect("write downstream crate root");
    fs::write(project.path().join("src/generated.rs"), generated).expect("write generated Rust");

    // Act
    let output = Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string()))
        .args(["check", "--release", "--quiet"])
        .env("CARGO_INCREMENTAL", "0")
        .env("RUSTFLAGS", "-Dwarnings")
        .env_remove("CARGO_TARGET_DIR")
        .current_dir(project.path())
        .output()
        .expect("check downstream generated crate");

    // Assert
    assert!(
        output.status.success(),
        "generated deprecated-field Object API was not warning-clean\nstatus: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
