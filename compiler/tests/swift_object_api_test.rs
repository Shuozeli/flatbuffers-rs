//! The object API and the JSON encoding of generated Swift, compiled with
//! `swiftc` and run with the official runtime. See
//! `docs/swift-java-kotlin.md` for the environment variables.

mod runtime_toolchain;

use std::path::{Path, PathBuf};
use std::process::Command;

use runtime_toolchain::{files_with_extension, flatc, run, Swift, Toolchain};
use serde_json::Value;

const TESTDATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/swift_object_api");

fn testdata(name: &str) -> PathBuf {
    Path::new(TESTDATA).join(name)
}

struct Driver {
    dir: tempfile::TempDir,
    program: PathBuf,
}

impl Driver {
    fn new(extra_flags: &[&str]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let generated = dir.path().join("generated");
        let mut flags = vec!["--swift", "--gen-object-api", "--gen-json-emit"];
        flags.extend(extra_flags);
        flatc(&flags, &generated, &testdata("scene.fbs"));
        let mut sources = files_with_extension(&generated, "swift");
        // All files of a module must import the runtime with the same access.
        let mut main = std::fs::read_to_string(testdata("main.swift")).unwrap();
        if extra_flags.contains(&"--swift-implementation-only") {
            main = main.replace("import FlatBuffers\n", "internal import FlatBuffers\n");
        }
        sources.push(dir.path().join("main.swift"));
        std::fs::write(sources.last().unwrap(), main).unwrap();
        let program = dir.path().join("driver");
        Swift::new().compile_program(&sources, &program);
        Self { dir, program }
    }

    /// Give the buffer of a JSON file to the driver and return the path of
    /// what it writes.
    fn run(&self, command: &str, case: &str) -> PathBuf {
        run_flatc(&["-b"], self.dir.path(), &testdata(case));
        let input = self.dir.path().join(case).with_extension("bin");
        let output = self.dir.path().join(format!("{command}.bin"));
        run(Command::new(&self.program)
            .arg(command)
            .args([&input, &output]));
        output
    }

    /// The JSON of a buffer, as our compiler prints it.
    fn json(&self, buffer: &Path) -> Value {
        run_flatc(&["--json", "--strict-json"], self.dir.path(), buffer);
        let text = std::fs::read_to_string(buffer.with_extension("json")).unwrap();
        serde_json::from_str(&text).unwrap()
    }
}

fn run_flatc(flags: &[&str], out: &Path, data: &Path) {
    run(Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(flags)
        .arg("-o")
        .arg(out)
        .arg(testdata("scene.fbs"))
        .arg("--")
        .arg(data));
}

/// Remove what the object API writes for absent fields: empty vectors and the
/// default of a string.
fn without_defaults(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            fields.retain(|name, value| {
                let is_empty = value.as_array().is_some_and(Vec::is_empty);
                !is_empty && !(name == "greeting" && value == "hello")
            });
            fields.values_mut().for_each(without_defaults);
        }
        Value::Array(values) => values.iter_mut().for_each(without_defaults),
        _ => {}
    }
}

fn read_json(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

fn keeps_all_values(driver: &Driver) {
    for case in ["full.json", "defaults.json"] {
        // Arrange
        let expected = read_json(&testdata(case));

        // Act
        let repacked = driver.run("repack", case);

        // Assert
        let mut actual = driver.json(&repacked);
        without_defaults(&mut actual);
        assert_eq!(actual, expected, "{case}");
    }
}

fn encodes_json(driver: &Driver) {
    for case in ["full.json", "defaults.json"] {
        // Arrange
        let expected = testdata(case).with_extension("encoded.json");

        // Act
        let encoded = driver.run("json", case);

        // Assert
        assert_eq!(read_json(&encoded), read_json(&expected), "{case}");
    }
}

#[test]
#[ignore = "needs swiftc and FLATBUFFERS_SOURCE"]
fn swift_objects_keep_all_values() {
    keeps_all_values(&Driver::new(&[]));
}

#[test]
#[ignore = "needs swiftc and FLATBUFFERS_SOURCE"]
fn swift_encodes_json() {
    encodes_json(&Driver::new(&[]));
}

#[test]
#[ignore = "needs swiftc and FLATBUFFERS_SOURCE"]
fn swift_internal_types_work_the_same() {
    let driver = Driver::new(&["--swift-implementation-only", "--gen-mutable"]);
    keeps_all_values(&driver);
    encodes_json(&driver);
}
