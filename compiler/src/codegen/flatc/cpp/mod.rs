//! C++ generator, a port of upstream's `idl_gen_cpp.cpp` (Apache-2.0).
//!
//! Text goes through a [`TemplateWriter`] whose keys keep their values between
//! calls, as in upstream, because some templates rely on a key that was set
//! while another declaration was written.

mod builders;
mod enums;
mod keys;
mod native_tables;
mod pack;
mod reflection;
mod root;
mod structs;
mod tables;
mod types;

use super::base::{file, GENERATED_WARNING};
use super::model::{Definition, Idl, StructDef};
use super::options::{IdlOptions, MiniReflect};
use super::writer::TemplateWriter;
use super::FLATC_VERSION;
use crate::codegen::{CodeGenError, GeneratedFile};
use types::{escape, native_name};

/// Fallible text of a type or an expression.
type Text = Result<String, CodeGenError>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum CppStandard {
    X0,
    Cpp11,
    Cpp17,
}

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let mut files = vec![Generator::new(idl)?.generate()?];
    if idl.opts.binary_schema_gen_embed {
        files.push(Generator::new(idl)?.generate_bfbs_embed()?);
    }
    Ok(files)
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    opts: &'a IdlOptions,
    std: CppStandard,
    /// Every enum gets an underlying type.
    only_fixed_enums: bool,
    scoped_enums: bool,
    prefixed_enums: bool,
    needs_64_bit_builder: bool,
    code: TemplateWriter,
    /// The namespace that is open.
    namespace: &'a [String],
}

impl<'a> Generator<'a> {
    fn new(idl: &'a Idl<'a>) -> Result<Self, CodeGenError> {
        let opts = idl.opts;
        let std = match opts.cpp_std.to_ascii_uppercase().as_str() {
            "C++0X" => CppStandard::X0,
            "" | "C++11" => CppStandard::Cpp11,
            "C++17" => CppStandard::Cpp17,
            _ => {
                return Err(CodeGenError::Unsupported(format!(
                    "unknown value of the '--cpp-std' switch: {}",
                    opts.cpp_std
                )))
            }
        };
        if opts.cpp_static_reflection && std < CppStandard::Cpp17 {
            return Err(CodeGenError::Unsupported(
                "--cpp-static-reflection requires using --cpp-std at \"C++17\" or higher"
                    .to_string(),
            ));
        }
        let scoped_enums = opts.scoped_enums || std == CppStandard::Cpp17;
        let mut code = TemplateWriter::new("");
        // Doc comments and default strings are written through templates, too.
        code.keep_unknown_keys();
        Ok(Self {
            idl,
            opts,
            std,
            only_fixed_enums: scoped_enums || std > CppStandard::X0,
            scoped_enums,
            prefixed_enums: opts.prefixed_enums && std != CppStandard::Cpp17,
            needs_64_bit_builder: idl
                .structs
                .iter()
                .flat_map(|def| &def.fields)
                .any(|field| field.offset64),
            code,
            namespace: &[],
        })
    }

    fn generate(mut self) -> Result<GeneratedFile, CodeGenError> {
        let idl = self.idl;
        let guard = include_guard(idl.file_name, &idl.current_namespace, "");
        self.gen_file_start(&guard);
        self.code.add("#include \"flatbuffers/flatbuffers.h\"");
        if idl.uses_flexbuffers {
            self.code.add("#include \"flatbuffers/flexbuffers.h\"");
            self.code.add("#include \"flatbuffers/flex_flat_util.h\"");
        }
        self.code.add("");
        self.gen_version_check();
        self.code.add("");
        if self.opts.include_dependence_headers {
            self.gen_include_dependencies();
        }
        self.gen_extra_includes();
        self.gen_embedded_includes();

        self.gen_forward_declarations()?;
        let structs = || idl.structs.iter().filter(|def| !def.def.generated);
        let enums = || idl.enums.iter().filter(|def| !def.def.generated);
        let reflects = self.opts.mini_reflect != MiniReflect::None;
        if reflects {
            for def in structs() {
                self.set_namespace(&def.def.namespace);
                self.gen_mini_reflect_pre(def);
            }
        }
        for def in enums() {
            self.set_namespace(&def.def.namespace);
            self.gen_enum(def)?;
        }
        for def in structs().filter(|def| def.fixed) {
            self.set_namespace(&def.def.namespace);
            self.gen_struct(def)?;
        }
        for def in structs().filter(|def| !def.fixed) {
            self.set_namespace(&def.def.namespace);
            self.gen_table(def)?;
        }
        for def in structs().filter(|def| !def.fixed) {
            self.set_namespace(&def.def.namespace);
            self.gen_table_post(def)?;
        }
        for def in enums().filter(|def| def.is_union) {
            self.set_namespace(&def.def.namespace);
            self.gen_union_post(def)?;
        }
        if reflects {
            for def in enums() {
                self.set_namespace(&def.def.namespace);
                self.gen_mini_reflect_enum(def)?;
            }
            for def in structs() {
                self.set_namespace(&def.def.namespace);
                self.gen_mini_reflect_struct(def)?;
            }
        }
        if let Some(root) = idl.root() {
            self.set_namespace(&root.def.namespace);
            self.gen_root_functions(root);
        }
        self.set_namespace(&[]);
        self.code.add(format!("#endif  // {guard}"));
        let path = self.generated_file_name("", idl.file_name);
        Ok(file(path, self.code.finish()?))
    }

    /// The header with the serialized schema of `--bfbs-gen-embed`.
    fn generate_bfbs_embed(mut self) -> Result<GeneratedFile, CodeGenError> {
        let idl = self.idl;
        let path = self.generated_file_name("", &format!("{}_bfbs", idl.file_name));
        let Some(root) = idl.root() else {
            self.code.add(format!("// {GENERATED_WARNING}\n\n"));
            self.code
                .add("// Binary schema not generated, no root struct found");
            return Ok(file(path, self.code.finish()?));
        };
        let guard = include_guard(idl.file_name, &root.def.namespace, "bfbs");
        self.gen_file_start(&guard);
        self.code.add("#include <cstddef>\n#include <cstdint>");
        self.set_namespace(&root.def.namespace);
        let bytes = &self.opts.binary_schema;
        self.code.set("STRUCT_NAME", escape(root.name()));
        self.code.add("struct {{STRUCT_NAME}}BinarySchema {");
        self.code.add("  static const uint8_t *data() {");
        self.code.add("    // Buffer containing the binary schema.");
        self.code.add(format!(
            "    alignas(uint64_t) static const uint8_t bfbsData[{}] = {{",
            bytes.len()
        ));
        self.code.add(hex_text(bytes));
        self.code.add("    };\n    return bfbsData;\n  }");
        self.code.add("  static size_t size() {");
        self.code.add(format!("    return {};", bytes.len()));
        self.code.add(
            "  }
  const uint8_t *begin() {
    return data();
  }
  const uint8_t *end() {
    return data() + size();
  }
};
",
        );
        self.set_namespace(&[]);
        self.code.add(format!("#endif  // {guard}"));
        Ok(file(path, self.code.finish()?))
    }

    /// The top of a header up to its own includes.
    fn gen_file_start(&mut self, guard: &str) {
        self.code.add(format!("// {GENERATED_WARNING}\n\n"));
        self.code.add(format!("#ifndef {guard}\n#define {guard}\n"));
        if self.opts.gen_nullable {
            self.code.add("#pragma clang system_header\n\n");
        }
    }

    /// The generated code works with exactly one version of the library.
    fn gen_version_check(&mut self) {
        self.code.add(
            "// Ensure the included flatbuffers.h is the same version as when this file was
// generated, otherwise it may not be compatible.",
        );
        let mut parts = FLATC_VERSION.split('.');
        let mut part = || parts.next().unwrap_or("0");
        let text = format!(
            "static_assert(FLATBUFFERS_VERSION_MAJOR == {} &&
              FLATBUFFERS_VERSION_MINOR == {} &&
              FLATBUFFERS_VERSION_REVISION == {},
             \"Non-compatible flatbuffers version included\");",
            part(),
            part(),
            part()
        );
        self.code.add(text);
    }

    fn gen_include_dependencies(&mut self) {
        let idl = self.idl;
        if self.opts.generate_object_based_api {
            for name in &idl.native_included_files {
                self.code.add(format!("#include \"{name}\""));
            }
        }
        for included in &idl.included_files {
            let name = &included.schema_name;
            let stem = name.rfind('.').map_or(name.as_str(), |at| &name[..at]);
            let name = if self.opts.keep_prefix {
                stem
            } else {
                stem.rfind(['/', '\\']).map_or(stem, |at| &stem[at + 1..])
            };
            let path = self.generated_file_name(&self.opts.include_prefix, name);
            self.code.add(format!("#include \"{path}\""));
        }
        if !idl.native_included_files.is_empty() || !idl.included_files.is_empty() {
            self.code.add("");
        }
    }

    fn gen_extra_includes(&mut self) {
        for name in &self.opts.cpp_includes {
            self.code.add(format!("#include \"{name}\""));
        }
        if !self.opts.cpp_includes.is_empty() {
            self.code.add("");
        }
    }

    fn gen_embedded_includes(&mut self) {
        if self.opts.binary_schema_gen_embed && self.idl.root().is_some() {
            let name = format!("{}_bfbs", self.idl.file_name);
            let path = self.generated_file_name(&self.opts.include_prefix, &name);
            self.code
                .add("// For access to the binary schema that produced this file.");
            self.code.add(format!("#include \"{path}\"\n"));
        }
    }

    /// All structs and tables may refer to each other.
    fn gen_forward_declarations(&mut self) -> Result<(), CodeGenError> {
        let idl = self.idl;
        let structs = || idl.structs.iter().filter(|def| !def.def.generated);
        for def in structs() {
            self.set_namespace(&def.def.namespace);
            let name = escape(def.name());
            self.code.add(format!("struct {name};"));
            if !def.fixed {
                self.code.add(format!("struct {name}Builder;"));
            }
            if self.opts.generate_object_based_api {
                let native = native_name(&name, def, self.opts);
                self.check_native_name(def, &native)?;
                if !def.fixed && !def.def.attributes.has("native_type") {
                    self.code.add(format!("struct {native};"));
                }
            }
            self.code.add("");
        }
        if self.opts.generate_object_based_api && self.opts.gen_compare {
            for def in structs().filter(|def| !def.def.attributes.has("native_type")) {
                self.set_namespace(&def.def.namespace);
                let native = self.native_name(def);
                self.code.add(format!(
                    "bool operator==(const {native} &lhs, const {native} &rhs);
bool operator!=(const {native} &lhs, const {native} &rhs);"
                ));
            }
            self.code.add("");
        }
        Ok(())
    }

    /// The object API type must not have the name of another type.
    fn check_native_name(&self, def: &StructDef, native: &str) -> Result<(), CodeGenError> {
        let collides = |other: &&StructDef| {
            !std::ptr::eq(*other, def)
                && other.def.namespace == def.def.namespace
                && escape(other.name()) == native
        };
        match self.idl.structs.iter().find(collides) {
            Some(other) => Err(CodeGenError::Unsupported(format!(
                "the object API type for '{}' collides with '{}'",
                def.name(),
                other.name()
            ))),
            None => Ok(()),
        }
    }

    fn generated_file_name(&self, directory: &str, name: &str) -> String {
        let extension = if self.opts.filename_extension.is_empty() {
            "h"
        } else {
            &self.opts.filename_extension
        };
        format!("{directory}{name}{}.{extension}", self.opts.filename_suffix)
    }

    fn builder(&self) -> &'static str {
        if self.needs_64_bit_builder {
            "::flatbuffers::FlatBufferBuilder64"
        } else {
            "::flatbuffers::FlatBufferBuilder"
        }
    }

    fn nullable(&self) -> &'static str {
        if self.opts.gen_nullable {
            " _Nullable "
        } else {
            ""
        }
    }

    fn gen_comment(&mut self, lines: &[String], prefix: &str) {
        let mut text = String::new();
        super::base::gen_comment(lines, &mut text, &super::base::TRIPLE_SLASH, prefix);
        self.code.add(text + "\\");
    }

    /// Close and open only the namespaces that differ from the current one.
    fn set_namespace(&mut self, namespace: &'a [String]) {
        let current = self.namespace;
        let common = current
            .iter()
            .zip(namespace)
            .take_while(|(a, b)| a == b)
            .count();
        for component in current[common..].iter().rev() {
            self.code.add(format!("}}  // namespace {component}"));
        }
        if current.len() != common {
            self.code.add("");
        }
        for component in &namespace[common..] {
            self.code.add(format!("namespace {component} {{"));
        }
        if namespace.len() != common {
            self.code.add("");
        }
        self.namespace = namespace;
    }

    /// The name of the object API type of a table, or the name of a struct.
    fn native_name(&self, def: &StructDef) -> String {
        native_name(&escape(def.name()), def, self.opts)
    }
}

fn include_guard(file_name: &str, namespace: &[String], postfix: &str) -> String {
    let mut guard = "FLATBUFFERS_GENERATED_".to_string();
    guard.extend(file_name.chars().filter(char::is_ascii_alphanumeric));
    guard.push('_');
    for component in namespace {
        guard.push_str(component);
        guard.push('_');
    }
    if !postfix.is_empty() {
        guard.push_str(postfix);
        guard.push('_');
    }
    guard.push_str("H_");
    guard.to_ascii_uppercase()
}

/// Upstream `BufferToHexText` with the arguments of the C++ generator.
fn hex_text(bytes: &[u8]) -> String {
    const PREFIX: &str = "      ";
    const MAX_LENGTH: usize = 105;
    let mut text = PREFIX.to_string();
    let mut line_start = 0;
    for (i, byte) in bytes.iter().enumerate() {
        text.push_str(&format!("0x{byte:02X}"));
        if i + 1 < bytes.len() {
            text.push(',');
            if text.len() >= line_start + MAX_LENGTH {
                text.push('\n');
                line_start = text.len();
                text.push_str(PREFIX);
            }
        }
    }
    text
}

/// `name` with its namespace, in C++ syntax.
fn wrap(def: &Definition) -> String {
    wrap_name(&def.namespace, &def.name)
}

fn wrap_name(namespace: &[String], name: &str) -> String {
    super::base::wrap_in_namespace("", "::", namespace, name)
}
