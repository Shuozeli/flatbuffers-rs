//! Real Swift, Java and Kotlin toolchains for the ignored tests.
//!
//! Everything comes from environment variables, and a missing one panics.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Checkout of the official FlatBuffers repository, for the runtimes.
const FLATBUFFERS_SOURCE: &str = "FLATBUFFERS_SOURCE";
/// The Kotlin compiler.
const KOTLINC: &str = "KOTLINC";
/// `kotlin-stdlib.jar`.
const KOTLIN_STDLIB: &str = "KOTLIN_STDLIB";

pub fn required_path(variable: &str) -> PathBuf {
    let value = std::env::var_os(variable)
        .unwrap_or_else(|| panic!("set {variable}; see docs/swift-java-kotlin.md"));
    let path = PathBuf::from(value);
    assert!(path.exists(), "{variable}: {} not found", path.display());
    path
}

fn java_tool(name: &str) -> PathBuf {
    required_path("JAVA_HOME").join("bin").join(name)
}

/// Run `command` and return its standard output; panic if it fails.
pub fn run(command: &mut Command) -> String {
    let output = command
        .output()
        .unwrap_or_else(|e| panic!("cannot start {command:?}: {e}"));
    assert!(
        output.status.success(),
        "{command:?} failed\n{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

/// Run this repository's compiler.
pub fn flatc(flags: &[&str], out_dir: &Path, schema: &Path) {
    run(Command::new(env!("CARGO_BIN_EXE_flatc"))
        .args(flags)
        .arg("-o")
        .arg(out_dir)
        .arg(schema));
}

/// All files below `dir` with the given extension, sorted.
pub fn files_with_extension(dir: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == extension) {
                files.push(path);
            }
        }
    }
    files.sort();
    files
}

pub trait Toolchain {
    /// The `flatc` flag of the language.
    fn flag(&self) -> &'static str;
    fn extension(&self) -> &'static str;
    /// Compile `sources` into `output`; the last source holds the `main`.
    /// Returns the command line that starts the program.
    fn compile_program(&self, sources: &[PathBuf], output: &Path) -> Vec<OsString>;
}

/// The runtime of one language, compiled once per test process.
fn runtime(
    cell: &'static OnceLock<tempfile::TempDir>,
    compile: impl FnOnce(&Path),
) -> &'static Path {
    cell.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        compile(dir.path());
        dir
    })
    .path()
}

pub struct Swift {
    runtime: &'static Path,
}

impl Swift {
    pub fn new() -> Self {
        static RUNTIME: OnceLock<tempfile::TempDir> = OnceLock::new();
        Self {
            runtime: runtime(&RUNTIME, |out| {
                let sources = required_path(FLATBUFFERS_SOURCE).join("swift/Sources");
                for module in ["Common", "FlatBuffers"] {
                    // Documentation.docc holds sample code, not runtime code.
                    let files = files_with_extension(&sources.join(module), "swift")
                        .into_iter()
                        .filter(|file| {
                            !file
                                .components()
                                .any(|c| c.as_os_str() == "Documentation.docc")
                        });
                    // Built file by file, the verifier of the 26.12.11 runtime
                    // crashes under Swift 6.3, with official generated code
                    // too. No -O: `require` is an assertion.
                    run(Self::swiftc(out)
                        .args([
                            "-wmo",
                            "-emit-library",
                            "-static",
                            "-emit-module",
                            "-module-name",
                        ])
                        .arg(module)
                        .arg("-emit-module-path")
                        .arg(out.join(format!("{module}.swiftmodule")))
                        .arg("-o")
                        .arg(out.join(format!("lib{module}.a")))
                        .args(files));
                }
            }),
        }
    }

    fn swiftc(runtime: &Path) -> Command {
        let mut command = Command::new("swiftc");
        // Fixed-length arrays use InlineArray, which needs macOS 26.
        if cfg!(target_os = "macos") {
            let arch = if cfg!(target_arch = "aarch64") {
                "arm64"
            } else {
                "x86_64"
            };
            command.args(["-target", &format!("{arch}-apple-macosx26.0")]);
        }
        command.arg("-I").arg(runtime);
        command
    }
}

impl Toolchain for Swift {
    fn flag(&self) -> &'static str {
        "--swift"
    }

    fn extension(&self) -> &'static str {
        "swift"
    }

    fn compile_program(&self, sources: &[PathBuf], output: &Path) -> Vec<OsString> {
        run(Self::swiftc(self.runtime)
            .arg("-L")
            .arg(self.runtime)
            .args(["-lFlatBuffers", "-lCommon", "-o"])
            .arg(output)
            .args(sources));
        vec![output.into()]
    }
}

/// The Java runtime, which Kotlin uses too.
fn java_runtime() -> &'static Path {
    static RUNTIME: OnceLock<tempfile::TempDir> = OnceLock::new();
    runtime(&RUNTIME, |out| {
        let sources = required_path(FLATBUFFERS_SOURCE).join("java/src/main/java");
        run(Command::new(java_tool("javac"))
            .args(["-nowarn", "-encoding", "UTF-8", "-d"])
            .arg(out)
            .args(files_with_extension(&sources, "java")));
    })
}

/// The command line that runs the main class of `main_file`.
fn java_command(class_path: &[&Path], main_file: Option<&PathBuf>, suffix: &str) -> Vec<OsString> {
    let class = main_file.and_then(|file| file.file_stem()).unwrap();
    vec![
        java_tool("java").into(),
        "-cp".into(),
        std::env::join_paths(class_path).unwrap(),
        format!("{}{suffix}", class.to_str().unwrap()).into(),
    ]
}

pub struct Java {
    runtime: &'static Path,
}

impl Java {
    pub fn new() -> Self {
        Self {
            runtime: java_runtime(),
        }
    }
}

impl Toolchain for Java {
    fn flag(&self) -> &'static str {
        "--java"
    }

    fn extension(&self) -> &'static str {
        "java"
    }

    fn compile_program(&self, sources: &[PathBuf], output: &Path) -> Vec<OsString> {
        run(Command::new(java_tool("javac"))
            .args(["-nowarn", "-encoding", "UTF-8", "-cp"])
            .arg(self.runtime)
            .arg("-d")
            .arg(output)
            .args(sources));
        java_command(&[output, self.runtime], sources.last(), "")
    }
}

/// The Kotlin compiler, to be given sources.
fn kotlinc(libraries: &[&Path], output: &Path) -> Command {
    let stdlib = required_path(KOTLIN_STDLIB);
    let class_path = libraries.iter().copied().chain([stdlib.as_path()]);
    let mut command = Command::new(required_path(KOTLINC));
    command
        .args(["-nowarn", "-no-stdlib"])
        .arg("-opt-in=kotlin.ExperimentalUnsignedTypes")
        .arg("-cp")
        .arg(std::env::join_paths(class_path).unwrap())
        .arg("-d")
        .arg(output);
    command
}

pub struct Kotlin {
    runtime: &'static Path,
}

impl Kotlin {
    pub fn new() -> Self {
        Self {
            runtime: java_runtime(),
        }
    }
}

impl Toolchain for Kotlin {
    fn flag(&self) -> &'static str {
        "--kotlin"
    }

    fn extension(&self) -> &'static str {
        "kt"
    }

    fn compile_program(&self, sources: &[PathBuf], output: &Path) -> Vec<OsString> {
        run(kotlinc(&[self.runtime], output).args(sources));
        let stdlib = required_path(KOTLIN_STDLIB);
        java_command(&[output, self.runtime, &stdlib], sources.last(), "Kt")
    }
}

/// Kotlin Multiplatform code, compiled for the JVM.
pub struct KotlinMultiplatform {
    runtime: &'static Path,
}

impl KotlinMultiplatform {
    pub fn new() -> Self {
        static RUNTIME: OnceLock<tempfile::TempDir> = OnceLock::new();
        Self {
            runtime: runtime(&RUNTIME, |out| {
                let sources =
                    required_path(FLATBUFFERS_SOURCE).join("kotlin/flatbuffers-kotlin/src");
                let common = files_with_extension(&sources.join("commonMain"), "kt");
                let mut common_list = OsString::from("-Xcommon-sources=");
                for (index, file) in common.iter().enumerate() {
                    if index > 0 {
                        common_list.push(",");
                    }
                    common_list.push(file);
                }
                // Sources that declare `kotlin.test` need the second option.
                run(kotlinc(&[], out)
                    .args(["-Xmulti-platform", "-Xallow-kotlin-package"])
                    .arg(common_list)
                    .args(&common)
                    .args(files_with_extension(&sources.join("jvmMain"), "kt"))
                    .arg(
                        Path::new(env!("CARGO_MANIFEST_DIR"))
                            .join("tests/runtime_toolchain/kotlin/KotlinTest.kt"),
                    ));
            }),
        }
    }
}

impl Toolchain for KotlinMultiplatform {
    fn flag(&self) -> &'static str {
        "--kotlin-kmp"
    }

    fn extension(&self) -> &'static str {
        "kt"
    }

    fn compile_program(&self, sources: &[PathBuf], output: &Path) -> Vec<OsString> {
        run(kotlinc(&[self.runtime], output).args(sources));
        let stdlib = required_path(KOTLIN_STDLIB);
        java_command(&[output, self.runtime, &stdlib], sources.last(), "Kt")
    }
}
