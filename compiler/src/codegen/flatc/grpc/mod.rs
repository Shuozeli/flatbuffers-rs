//! gRPC service code, a port of upstream's `idl_gen_grpc.cpp` and of the
//! interface in `grpc/src/compiler/schema_interface.h`.

mod cpp;
mod go;
mod java;
mod python;
mod swift;
mod ts;

use std::collections::BTreeMap;

use super::model::{Definition, Idl, ServiceDef, StructDef};
use super::GrpcLanguage;
use crate::codegen::{CodeGenError, GeneratedFile};

pub(crate) use swift::warnings as swift_warnings;

pub(super) fn generate(
    idl: &Idl<'_>,
    language: GrpcLanguage,
) -> Result<Vec<GeneratedFile>, CodeGenError> {
    if idl.services.iter().all(|service| service.def.generated) {
        return Ok(Vec::new());
    }
    // Like upstream, this includes the services of included files, as long as
    // the schema itself has a service.
    let services: Vec<Service<'_>> = idl
        .services
        .iter()
        .map(|service| Service::new(idl, service))
        .collect();
    let files = match language {
        GrpcLanguage::Cpp => cpp::generate(idl, &services),
        GrpcLanguage::Go => go::generate(idl, &services),
        GrpcLanguage::Java => java::generate(idl, &services),
        GrpcLanguage::Python => python::generate(idl, &services),
        GrpcLanguage::Swift => swift::generate(idl, &services),
        GrpcLanguage::TypeScript => ts::generate(idl, &services),
    }?;
    Ok(keep_last_of_each_path(files))
}

/// Upstream writes some files several times, so that only the last version is
/// left.
fn keep_last_of_each_path(files: Vec<GeneratedFile>) -> Vec<GeneratedFile> {
    let mut kept: Vec<GeneratedFile> = Vec::with_capacity(files.len());
    for file in files {
        match kept.iter_mut().find(|other| other.path == file.path) {
            Some(other) => other.code = file.code,
            None => kept.push(file),
        }
    }
    kept
}

/// The `streaming` attribute of a method. Unknown values mean `None`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Streaming {
    None,
    Client,
    Server,
    Bidi,
}

impl Streaming {
    /// Whether the client sends a stream.
    fn client_streams(self) -> bool {
        matches!(self, Self::Client | Self::Bidi)
    }

    /// Whether the server sends a stream.
    fn server_streams(self) -> bool {
        matches!(self, Self::Server | Self::Bidi)
    }
}

struct Method<'a> {
    def: &'a Definition,
    input: &'a StructDef,
    output: &'a StructDef,
    streaming: Streaming,
}

impl Method<'_> {
    fn name(&self) -> &str {
        &self.def.name
    }
}

struct Service<'a> {
    def: &'a Definition,
    methods: Vec<Method<'a>>,
}

impl<'a> Service<'a> {
    fn new(idl: &'a Idl<'_>, service: &'a ServiceDef) -> Self {
        let methods = service.calls.iter().map(|call| Method {
            def: &call.def,
            input: idl.struct_def(call.request),
            output: idl.struct_def(call.response),
            streaming: match call.def.attributes.lookup("streaming") {
                Some("client") => Streaming::Client,
                Some("server") => Streaming::Server,
                Some("bidi") => Streaming::Bidi,
                _ => Streaming::None,
            },
        });
        Self {
            def: &service.def,
            methods: methods.collect(),
        }
    }

    fn name(&self) -> &str {
        &self.def.name
    }

    fn is_internal(&self) -> bool {
        self.def.attributes.has("private")
    }
}

/// `components` joined by dots, with a dot at the end unless empty.
fn dotted_prefix(components: &[String]) -> String {
    components
        .iter()
        .map(|component| format!("{component}."))
        .collect()
}

/// Upstream `StripExtension`: also cuts at a dot in a directory name.
fn strip_extension(path: &str) -> &str {
    path.rfind('.').map_or(path, |dot| &path[..dot])
}

/// Upstream `StripPath`.
fn strip_path(path: &str) -> &str {
    path.rfind(['/', '\\'])
        .map_or(path, |separator| &path[separator + 1..])
}

/// Values of the placeholders of [`Printer::print`].
#[derive(Debug, Clone, Default)]
struct Vars {
    values: BTreeMap<String, String>,
}

impl Vars {
    fn new<const N: usize>(values: [(&str, &str); N]) -> Self {
        let mut vars = Self::default();
        vars.set_all(values);
        vars
    }

    fn set(&mut self, name: &str, value: impl Into<String>) {
        self.values.insert(name.to_string(), value.into());
    }

    fn set_all<const N: usize>(&mut self, values: [(&str, &str); N]) {
        for (name, value) in values {
            self.set(name, value);
        }
    }

    /// The value of `name`, empty if it was never set.
    fn get(&self, name: &str) -> &str {
        self.values.get(name).map_or("", String::as_str)
    }

    /// Replace `$name$` by its value, and then the placeholders in the values.
    /// Stops at the first unknown name, as upstream does. `None` if a value
    /// contains itself, for which upstream never ends.
    fn expand(&self, template: &str) -> Option<String> {
        const MAX_REPLACEMENTS: usize = 10_000;
        const MAX_LENGTH: usize = 1 << 20;

        let mut text = template.to_string();
        for _ in 0..MAX_REPLACEMENTS {
            let placeholder = text.find('$').and_then(|begin| {
                let end = begin + 1 + text[begin + 1..].find('$')?;
                let value = self.values.get(&text[begin + 1..end])?;
                Some((begin..=end, value))
            });
            let Some((range, value)) = placeholder else {
                return Some(text);
            };
            text.replace_range(range, value);
            if text.len() > MAX_LENGTH {
                return None;
            }
        }
        None
    }
}

/// Upstream `FlatBufPrinter`. Every call starts with the current indentation,
/// even in the middle of a line.
struct Printer {
    out: String,
    indent_unit: &'static str,
    level: usize,
    endless: Option<String>,
}

impl Printer {
    fn new(indent_unit: &'static str) -> Self {
        Self {
            out: String::new(),
            indent_unit,
            level: 0,
            endless: None,
        }
    }

    fn print(&mut self, vars: &Vars, template: &str) {
        match vars.expand(template) {
            Some(text) => self.text(&text),
            None => {
                self.endless.get_or_insert_with(|| template.to_string());
            }
        }
    }

    /// Print every line on its own, so that a `$` in the name of the schema does
    /// not stop the replacement in the lines after it.
    fn print_lines(&mut self, vars: &Vars, template: &str) {
        for line in template.split_inclusive('\n') {
            self.print(vars, line);
        }
    }

    /// Print `text` as it is.
    fn text(&mut self, text: &str) {
        for line in text.split_inclusive('\n') {
            for _ in 0..self.level {
                self.out.push_str(self.indent_unit);
            }
            self.out.push_str(line);
        }
    }

    fn indent(&mut self) {
        self.level += 1;
    }

    fn outdent(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    fn finish(self) -> Result<String, CodeGenError> {
        match self.endless {
            Some(template) => Err(CodeGenError::Unsupported(format!(
                "a comment of a service refers to itself with a '$' placeholder in '{}'",
                template.trim()
            ))),
            None => Ok(self.out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expansion_stops_at_the_first_unknown_placeholder() {
        // Arrange
        let vars = Vars::new([("a", "<$b$>"), ("b", "1")]);

        // Act
        let text = vars.expand("$a$ costs $5 or $b$");

        // Assert
        assert_eq!(text.as_deref(), Some("<1> costs $5 or $b$"));
    }

    #[test]
    fn a_value_that_contains_itself_is_an_error() {
        // Arrange
        let mut printer = Printer::new("  ");

        // Act
        printer.print(&Vars::new([("line", "see $line$")]), " * $line$\n");
        let result = printer.finish();

        // Assert
        assert!(matches!(result, Err(CodeGenError::Unsupported(_))));
    }

    #[test]
    fn printing_indents_every_line_and_every_call() {
        // Arrange
        let mut printer = Printer::new("  ");
        printer.indent();

        // Act
        printer.text("typedef ");
        printer.text("A;\n\nB\n");
        printer.text("");
        let text = printer.finish().unwrap();

        // Assert
        assert_eq!(text, "  typedef   A;\n  \n  B\n");
    }
}
