//! Read and write FlatBuffers in Swift, Java and Kotlin and compare with Rust.
//!
//! For each case, both sides build the same message. Every buffer is then read
//! by both sides, and the two text dumps must be equal. The Rust reader also
//! runs the verifier over every buffer another language wrote.
//!
//! The tests need real toolchains, so they are ignored by default:
//!
//! ```text
//! cargo test --release -p flatc-rs \
//!     --test runtime_language_round_trip_test -- --ignored
//! ```
//!
//! A missing tool is a failure, never a silent pass. See
//! `docs/swift-java-kotlin.md` for the environment variables.

mod runtime_toolchain;

use flatbuffers::{FlatBufferBuilder, WIPOffset};
use runtime_toolchain::{files_with_extension, flatc, run, Java, Kotlin, Swift, Toolchain};
use std::cmp::Ordering;
use std::ffi::OsString;
use std::fmt::Display;
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

#[allow(
    dead_code,
    unused_imports,
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    clippy::all
)]
mod generated {
    extern crate flatbuffers;
    include!("../testdata/runtime_languages/round_trip_generated.rs");
}

use generated::common::types::{Level, Signed, Vec as Vec2, Wide};
use generated::round_trip::*;

const TESTDATA: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/runtime_languages");
const CASES: [&str; 4] = ["defaults", "zeros", "full", "prefixed"];

// Order by UTF-8 bytes, by UTF-16 units and by locale all differ here.
const NAMES: [&str; 8] = [
    "b",
    "",
    "\u{e9}",
    "ab",
    "\u{4f60}\u{597d}",
    "z",
    "\u{1f600}",
    "\u{ff5e}",
];
const IDS: [u64; 4] = [(1 << 63) + 1, 1, 0, 5];
const SEQS: [i32; 4] = [7, 0, i32::MIN, -5];

// ---------------------------------------------------------------------------
// The Rust side
// ---------------------------------------------------------------------------

fn build(case: &str) -> std::vec::Vec<u8> {
    let mut b = FlatBufferBuilder::new();
    match case {
        "defaults" => {
            let title = Some(b.create_string("only"));
            let root = Root::create(
                &mut b,
                &RootArgs {
                    title,
                    ..Default::default()
                },
            );
            finish_root_buffer(&mut b, root);
        }
        "zeros" => {
            let root = zeros(&mut b);
            finish_root_buffer(&mut b, root);
        }
        "full" => {
            let root = full(&mut b);
            finish_root_buffer(&mut b, root);
        }
        "prefixed" => {
            let root = full(&mut b);
            finish_size_prefixed_root_buffer(&mut b, root);
        }
        _ => panic!("unknown case {case}"),
    }
    b.finished_data().to_vec()
}

fn zeros<'a>(b: &mut FlatBufferBuilder<'a>) -> WIPOffset<Root<'a>> {
    let title = Some(b.create_string(""));
    let text = Some(b.create_string(""));
    let tag = Some(b.create_string("tag"));
    let label = Label::create(b, &LabelArgs { text: tag });
    let flags = Some(b.create_vector::<bool>(&[]));
    let names = Some(b.create_vector::<WIPOffset<&str>>(&[]));
    Root::create(
        b,
        &RootArgs {
            b: false,
            i8_: 0,
            u8_: 0,
            i16_: 0,
            u16_: 0,
            i32_: 0,
            u32_: 0,
            i64_: 0,
            u64_: 0,
            f32_: 0.0,
            f64_: 0.0,
            level: Level::Low,
            signed: Signed::Zero,
            wide: Wide::None,
            opt_bool: Some(false),
            opt_i32: Some(0),
            opt_u64: Some(0),
            opt_f64: Some(0.0),
            opt_level: Some(Level::Low),
            title,
            text,
            shape_type: Shape::Label,
            shape: Some(label.as_union_value()),
            flags,
            names,
            ..Default::default()
        },
    )
}

/// `keys` with their original positions, in key order.
fn sorted<K: Copy + Ord>(keys: &[K]) -> std::vec::Vec<(i32, K)> {
    let mut pairs: std::vec::Vec<_> = (0..).zip(keys.iter().copied()).collect();
    pairs.sort_by_key(|pair| pair.1);
    pairs
}

fn full<'a>(b: &mut FlatBufferBuilder<'a>) -> WIPOffset<Root<'a>> {
    let mut inner = FlatBufferBuilder::new();
    let circle = Circle::create(&mut inner, &CircleArgs { radius: 9.25 });
    inner.finish(circle, None);
    let nested = Some(b.create_vector(inner.finished_data()));

    let title = Some(b.create_string("child"));
    let next = Root::create(
        b,
        &RootArgs {
            title,
            i32_: 77,
            ..Default::default()
        },
    );

    let mut items = std::vec::Vec::new();
    for (amount, name) in sorted(&NAMES) {
        let name = Some(b.create_string(name));
        items.push(Item::create(b, &ItemArgs { name, amount }));
    }
    let mut counters = std::vec::Vec::new();
    for (value, id) in sorted(&IDS) {
        counters.push(Counter::create(b, &CounterArgs { id, value }));
    }
    let mut tickets = std::vec::Vec::new();
    for (value, seq) in sorted(&SEQS) {
        tickets.push(Ticket::create(b, &TicketArgs { seq, value }));
    }
    let names = [b.create_string("x"), b.create_string("\u{fc}")];
    let circle = Circle::create(b, &CircleArgs { radius: 2.5 });
    let shape = Circle::create(b, &CircleArgs { radius: 1.5 });
    let vec = Vec2::new(5.0, 6.0);
    let packed = Packed::new(
        true,
        -7,
        Level::High,
        &Inner::new(201, -9),
        60001,
        &[-1, 0, 32767],
        &[Inner::new(1, -3), Inner::new(202, 4)],
        &[203, 5],
    );
    let args = RootArgs {
        b: false,
        i8_: i8::MIN,
        u8_: 254,
        i16_: i16::MIN,
        u16_: u16::MAX,
        i32_: i32::MIN,
        u32_: u32::MAX,
        i64_: i64::MIN,
        u64_: u64::MAX,
        f32_: 1.25,
        f64_: 1e-300,
        level: Level::Mid,
        signed: Signed::Plus,
        wide: Wide::None,
        opt_bool: Some(true),
        opt_i32: Some(-1),
        opt_u64: Some(u64::MAX),
        opt_f64: Some(0.5),
        opt_level: Some(Level::High),
        title: Some(b.create_string("full")),
        text: Some(b.create_string("h\u{e9}llo \u{4e16}\u{754c}")),
        class: 11,
        func: 12,
        object: 13,
        vec: Some(&vec),
        packed: Some(&packed),
        circle: Some(circle),
        shape_type: Shape::Circle,
        shape: Some(shape.as_union_value()),
        flags: Some(b.create_vector(&[true, false, true])),
        bytes: Some(b.create_vector(&[0u8, 255, 127])),
        longs: Some(b.create_vector(&[1, u64::MAX])),
        doubles: Some(b.create_vector(&[0.1, -1e300])),
        levels: Some(b.create_vector(&[Level::High, Level::Mid])),
        names: Some(b.create_vector(&names)),
        points: Some(b.create_vector(&[Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0)])),
        items: Some(b.create_vector(&items)),
        counters: Some(b.create_vector(&counters)),
        tickets: Some(b.create_vector(&tickets)),
        nested,
        next: Some(next),
    };
    Root::create(b, &args)
}

fn opt(value: Option<impl Display>) -> String {
    value.map_or_else(|| "none".to_string(), |v| v.to_string())
}

fn list<T: Display>(values: impl IntoIterator<Item = T>) -> String {
    let texts: std::vec::Vec<_> = values.into_iter().map(|v| v.to_string()).collect();
    format!("[{}]", texts.join(","))
}

fn show_vec(v: &Vec2) -> String {
    format!("{}/{}", v.x().to_bits(), v.y().to_bits())
}

fn show_packed(p: &Packed) -> String {
    let inner = |i: &Inner| format!("{}/{}", i.tag(), i.count());
    format!(
        "{} {} {} {} {} {} {} {} {}",
        p.flag(),
        p.tiny(),
        p.level().0,
        p.inner().tag(),
        p.inner().count(),
        p.small(),
        list(p.grid().iter()),
        list(p.cells().iter().map(inner)),
        list(p.codes().iter()),
    )
}

fn show_shape(r: &Root) -> String {
    match r.shape_type() {
        Shape::NONE => "none".to_string(),
        Shape::Circle => format!("Circle {}", r.shape_as_circle().unwrap().radius().to_bits()),
        Shape::Label => format!("Label {}", r.shape_as_label().unwrap().text().unwrap()),
        other => panic!("unknown shape {other:?}"),
    }
}

/// Verify `bytes` and print every field, in the format of the drivers.
fn dump(bytes: &[u8], prefixed: bool) -> String {
    let (r, identifier) = if prefixed {
        let root = size_prefixed_root_as_root(bytes);
        (root, root_size_prefixed_buffer_has_identifier(bytes))
    } else {
        (root_as_root(bytes), root_buffer_has_identifier(bytes))
    };
    let r = r.unwrap_or_else(|e| panic!("the Rust verifier rejects the buffer: {e}"));
    let mut out = String::new();
    let mut line = |name: &str, value: String| writeln!(out, "{name}={value}").unwrap();
    line("identifier", identifier.to_string());
    line("b", r.b().to_string());
    line("i8", r.i8_().to_string());
    line("u8", r.u8_().to_string());
    line("i16", r.i16_().to_string());
    line("u16", r.u16_().to_string());
    line("i32", r.i32_().to_string());
    line("u32", r.u32_().to_string());
    line("i64", r.i64_().to_string());
    line("u64", r.u64_().to_string());
    line("f32", r.f32_().to_bits().to_string());
    line("f64", r.f64_().to_bits().to_string());
    line("level", r.level().0.to_string());
    line("signed", r.signed().0.to_string());
    line("wide", r.wide().bits().to_string());
    line("opt_bool", opt(r.opt_bool()));
    line("opt_i32", opt(r.opt_i32()));
    line("opt_u64", opt(r.opt_u64()));
    line("opt_f64", opt(r.opt_f64().map(f64::to_bits)));
    line("opt_level", opt(r.opt_level().map(|l| l.0)));
    line("title", r.title().to_string());
    line("text", opt(r.text().map(|t| format!("'{t}'"))));
    line("class", r.class().to_string());
    line("func", r.func().to_string());
    line("object", r.object().to_string());
    line("vec", opt(r.vec().map(show_vec)));
    line("packed", opt(r.packed().map(show_packed)));
    line("circle", opt(r.circle().map(|c| c.radius().to_bits())));
    line("shape", show_shape(&r));
    line("flags", list(r.flags().into_iter().flatten()));
    line("bytes", list(r.bytes().into_iter().flatten()));
    line("longs", list(r.longs().into_iter().flatten()));
    let doubles = r.doubles().into_iter().flatten();
    line("doubles", list(doubles.map(f64::to_bits)));
    line(
        "levels",
        list(r.levels().into_iter().flatten().map(|l| l.0)),
    );
    line("names", list(r.names().into_iter().flatten()));
    line(
        "points",
        list(r.points().into_iter().flatten().map(show_vec)),
    );
    let items = r.items().into_iter().flatten();
    line(
        "items",
        list(items.map(|i| format!("{}:{}", i.name(), i.amount()))),
    );
    let counters = r.counters().into_iter().flatten();
    line(
        "counters",
        list(counters.map(|c| format!("{}:{}", c.id(), c.value()))),
    );
    let tickets = r.tickets().into_iter().flatten();
    line(
        "tickets",
        list(tickets.map(|t| format!("{}:{}", t.seq(), t.value()))),
    );

    let item = |key: &str| {
        let by_key = |i: &Item, k: &&str| -> Ordering { i.key_compare_with_value(k) };
        r.items()?.lookup_by_key(key, by_key).map(|i| i.amount())
    };
    let counter = |key: u64| {
        let by_key = |c: &Counter, k: &u64| -> Ordering { c.key_compare_with_value(*k) };
        r.counters()?.lookup_by_key(key, by_key).map(|c| c.value())
    };
    let ticket = |key: i32| {
        let by_key = |t: &Ticket, k: &i32| -> Ordering { t.key_compare_with_value(*k) };
        r.tickets()?.lookup_by_key(key, by_key).map(|t| t.value())
    };
    line("item_by_key", list(NAMES.map(|k| opt(item(k)))));
    line("counter_by_key", list(IDS.map(|k| opt(counter(k)))));
    line("ticket_by_key", list(SEQS.map(|k| opt(ticket(k)))));
    line(
        "missing_keys",
        format!(
            "{}{}{}",
            item("absent").is_none(),
            counter(4).is_none(),
            ticket(4).is_none()
        ),
    );
    let nested = r.nested_nested_flatbuffer();
    line("nested", opt(nested.map(|c| c.radius().to_bits())));
    line(
        "next",
        opt(r.next().map(|n| format!("{}:{}", n.title(), n.i32_()))),
    );
    out
}

// ---------------------------------------------------------------------------
// The other languages
// ---------------------------------------------------------------------------

/// A compiled driver, called as `write CASE FILE`, `read CASE FILE` or
/// `mutate IN OUT`.
struct Driver {
    dir: tempfile::TempDir,
    command_line: std::vec::Vec<OsString>,
}

impl Driver {
    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(&self.command_line[0]);
        command.args(&self.command_line[1..]).args(arguments);
        command
    }

    fn write(&self, case: &str) -> std::vec::Vec<u8> {
        let file = self.dir.path().join(format!("{case}.bin"));
        run(&mut self.command(&["write", case, text(&file)]));
        std::fs::read(file).unwrap()
    }

    fn read(&self, case: &str, bytes: &[u8]) -> String {
        let file = self.dir.path().join("input.bin");
        std::fs::write(&file, bytes).unwrap();
        run(&mut self.command(&["read", case, text(&file)]))
    }

    fn mutate(&self, bytes: &[u8]) -> std::vec::Vec<u8> {
        let input = self.dir.path().join("input.bin");
        let output = self.dir.path().join("output.bin");
        std::fs::write(&input, bytes).unwrap();
        run(&mut self.command(&["mutate", text(&input), text(&output)]));
        std::fs::read(output).unwrap()
    }
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap()
}

/// Generate code for the test schema and compile it with the driver.
fn compile(toolchain: &dyn Toolchain, driver: &str) -> Driver {
    let dir = tempfile::tempdir().unwrap();
    let generated = dir.path().join("generated");
    let schema = Path::new(TESTDATA).join("round_trip.fbs");
    flatc(
        &[
            toolchain.flag(),
            "--gen-all",
            "--gen-mutable",
            "--no-warnings",
        ],
        &generated,
        &schema,
    );
    let mut sources = files_with_extension(&generated, toolchain.extension());
    sources.push(Path::new(TESTDATA).join(driver));
    let command_line = toolchain.compile_program(&sources, &dir.path().join("driver"));
    Driver { dir, command_line }
}

fn swift_driver() -> Driver {
    compile(&Swift::new(), "main.swift")
}

fn java_driver() -> Driver {
    compile(&Java::new(), "Driver.java")
}

fn kotlin_driver() -> Driver {
    compile(&Kotlin::new(), "Driver.kt")
}

fn reads_what_rust_writes(driver: &Driver) {
    for case in CASES {
        // Arrange
        let bytes = build(case);

        // Act
        let actual = driver.read(case, &bytes);

        // Assert
        assert_eq!(actual, dump(&bytes, case == "prefixed"), "case {case}");
    }
}

fn writes_what_rust_reads(driver: &Driver) {
    for case in CASES {
        // Arrange
        let expected = dump(&build(case), case == "prefixed");

        // Act
        let bytes = driver.write(case);

        // Assert
        assert_eq!(dump(&bytes, case == "prefixed"), expected, "case {case}");
        assert_eq!(
            driver.read(case, &bytes),
            expected,
            "own reader, case {case}"
        );
    }
}

fn mutates_in_place(driver: &Driver) {
    // Arrange
    let bytes = build("full");

    // Act
    let mutated = driver.mutate(&bytes);

    // Assert
    let root = root_as_root(&mutated).unwrap();
    assert_eq!(mutated.len(), bytes.len());
    assert_eq!(root.i32_(), 99);
    assert_eq!(root.u8_(), 255);
    assert_eq!(root.level(), Level::Mid);
    assert_eq!(root.packed().unwrap().small(), 65535);
    assert_eq!(root.packed().unwrap().inner().tag(), 254);
    assert_eq!(root.packed().unwrap().inner().count(), -9);
    assert_eq!(root.longs().unwrap().get(1), u64::MAX - 1);
}

fn reports_a_foreign_identifier(driver: &Driver) {
    // Arrange
    let mut bytes = build("defaults");
    bytes[4..8].copy_from_slice(b"XXXX");

    // Act
    let actual = driver.read("defaults", &bytes);

    // Assert
    assert_eq!(actual.lines().next(), Some("identifier=false"));
}

fn refuses_a_missing_required_field(driver: &Driver, message: &str) {
    // Arrange
    let file = driver.dir.path().join("missing.bin");
    let mut command = driver.command(&["write", "missing-required", text(&file)]);

    // Act
    let output = command.output().unwrap();

    // Assert
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains(message), "unexpected error: {stderr}");
    assert!(!file.exists());
}

macro_rules! language_tests {
    ($language:ident, $driver:ident, $reason:literal, $missing_field:literal) => {
        mod $language {
            #[test]
            #[ignore = $reason]
            fn reads_what_rust_writes() {
                super::reads_what_rust_writes(&super::$driver());
            }

            #[test]
            #[ignore = $reason]
            fn writes_what_rust_reads() {
                super::writes_what_rust_reads(&super::$driver());
            }

            #[test]
            #[ignore = $reason]
            fn mutates_in_place() {
                super::mutates_in_place(&super::$driver());
            }

            #[test]
            #[ignore = $reason]
            fn reports_a_foreign_identifier() {
                super::reports_a_foreign_identifier(&super::$driver());
            }

            #[test]
            #[ignore = $reason]
            fn refuses_a_missing_required_field() {
                super::refuses_a_missing_required_field(&super::$driver(), $missing_field);
            }
        }
    };
}

language_tests!(
    swift,
    swift_driver,
    "needs swiftc and FLATBUFFERS_SOURCE",
    "requires the following field"
);
language_tests!(
    java,
    java_driver,
    "needs JAVA_HOME and FLATBUFFERS_SOURCE",
    "field 42 must be set"
);
language_tests!(
    kotlin,
    kotlin_driver,
    "needs JAVA_HOME, KOTLINC, KOTLIN_STDLIB and FLATBUFFERS_SOURCE",
    "field 42 must be set"
);

/// The message goes from JSON through Java objects and back to JSON. It has no
/// absent vectors, because the objects of upstream make them empty.
#[test]
#[ignore = "needs JAVA_HOME and FLATBUFFERS_SOURCE"]
fn java_objects_keep_every_value() {
    // Arrange
    let java = Java::new();
    let dir = tempfile::tempdir().unwrap();
    let schema = Path::new(TESTDATA).join("object_api.fbs");
    let json = Path::new(TESTDATA).join("object_api.json");
    let compiler = |args: &[&str]| {
        let out = format!("{}/", dir.path().display());
        run(Command::new(env!("CARGO_BIN_EXE_flatc"))
            .args(["--no-warnings", "-o", &out])
            .args(args))
    };
    compiler(&["-b", text(&schema), "--", text(&json)]);
    let written_by_rust = dir.path().join("object_api.bin");
    let object_names = ["--object-prefix", "O", "--object-suffix", "X"];
    let mut flags = vec!["--java", "--gen-object-api"];
    flags.extend(object_names);
    flatc(&flags, &dir.path().join("code"), &schema);
    let mut sources = files_with_extension(&dir.path().join("code"), "java");
    sources.push(Path::new(TESTDATA).join("Repack.java"));
    let program = java.compile_program(&sources, &dir.path().join("classes"));
    let written_by_java = dir.path().join("repacked.bin");

    // Act
    run(Command::new(&program[0])
        .args(&program[1..])
        .args([text(&written_by_rust), text(&written_by_java)]));

    // Assert
    let as_json = |buffer: &Path| {
        let json = ["--json", "--raw-binary", text(&schema), "--", text(buffer)];
        compiler(&json);
        std::fs::read_to_string(buffer.with_extension("json")).unwrap()
    };
    let expected = as_json(&written_by_rust);
    assert!(expected.contains("second"), "{expected}");
    assert_eq!(as_json(&written_by_java), expected);
}

// ---------------------------------------------------------------------------
// Checks of the test itself, run everywhere
// ---------------------------------------------------------------------------

#[test]
fn checked_in_rust_code_matches_the_schema() {
    // Arrange
    let dir = tempfile::tempdir().unwrap();
    let schema = Path::new(TESTDATA).join("round_trip.fbs");

    // Act
    flatc(&["--rust", "--gen-all"], dir.path(), &schema);

    // Assert
    let name = "round_trip_generated.rs";
    let actual = std::fs::read_to_string(dir.path().join(name)).unwrap();
    let expected = std::fs::read_to_string(Path::new(TESTDATA).join(name)).unwrap();
    assert!(
        actual == expected,
        "{name} is out of date; regenerate it with flatc --rust --gen-all"
    );
}

#[test]
fn rust_cases_differ_and_keep_their_keys_findable() {
    // Arrange
    let bytes = CASES.map(build);

    // Act
    let [defaults, zeros, full, prefixed] =
        [0, 1, 2, 3].map(|i| dump(&bytes[i], CASES[i] == "prefixed"));

    // Assert
    assert!(defaults != zeros && zeros != full);
    assert_eq!(full, prefixed);
    assert!(full.contains("item_by_key=[0,1,2,3,4,5,6,7]"));
    assert!(full.contains("counter_by_key=[0,1,2,3]"));
    assert!(full.contains("ticket_by_key=[0,1,2,3]"));
}
