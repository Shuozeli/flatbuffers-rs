//! Go generator, a port of upstream's `idl_gen_go.cpp` (Apache-2.0).

mod accessors;
mod builders;
mod object_api;

use std::collections::BTreeMap;

use super::base::{file, gen_comment, generated_file_name, unsupported, TRIPLE_SLASH as COMMENT};
use super::model::{BaseType, Definition, EnumDef, EnumVal, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use crate::codegen::{CodeGenError, GeneratedFile};

/// See <https://golang.org/ref/spec#Keywords>.
const KEYWORDS: &[&str] = &[
    "break",
    "default",
    "func",
    "interface",
    "select",
    "case",
    "defer",
    "go",
    "map",
    "struct",
    "chan",
    "else",
    "goto",
    "package",
    "switch",
    "const",
    "fallthrough",
    "if",
    "range",
    "type",
    "continue",
    "for",
    "import",
    "return",
    "var",
];

/// Functions with the name of a type in their name use upper camel case for
/// everything but that name, which is kept.
fn namer_config() -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::Keep,
        methods: Case::UpperCamel,
        functions: Case::UpperCamel,
        fields: Case::UpperCamel,
        variables: Case::LowerCamel,
        variants: Case::Keep,
        enum_variant_seperator: "",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::Keep,
        namespace_seperator: "__",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "_",
        filenames: Case::Keep,
        directories: Case::Keep,
        filename_suffix: String::new(),
        filename_extension: ".go".to_string(),
    }
}

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let mut generator = Generator {
        idl,
        namer: IdlNamer::new(namer_config().with_flag_options(idl.opts), KEYWORDS),
        go_namespace: split_namespace(&idl.opts.go_namespace),
        current_namespace: &[],
        imports: Imports::default(),
        code: String::new(),
    };
    if idl.opts.one_file {
        generator.one_file()
    } else {
        generator.file_per_type()
    }
}

/// The components of `A.B`, like repeated `std::getline` calls.
fn split_namespace(namespace: &str) -> Vec<String> {
    let mut components: Vec<String> = namespace.split('.').map(str::to_string).collect();
    if components.last().is_some_and(String::is_empty) {
        components.pop();
    }
    components
}

/// What the code of a file refers to outside its package.
#[derive(Default)]
struct Imports {
    /// Namespaces, and the first type used of each.
    namespaces: BTreeMap<Vec<String>, String>,
    math: bool,
    bytes: bool,
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
    /// Replaces the package of all types (`--go-namespace`).
    go_namespace: Vec<String>,
    current_namespace: &'a [String],
    imports: Imports,
    /// The code of the current type.
    code: String,
}

impl<'a> Generator<'a> {
    fn one_file(&mut self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let mut body = String::new();
        for def in &self.idl.enums {
            self.gen_enum_with_object_api(def)?;
            body.push_str(&std::mem::take(&mut self.code));
        }
        for def in &self.idl.structs {
            self.gen_struct(def)?;
            body.push_str(&std::mem::take(&mut self.code));
        }
        let package = self.go_namespace.last().map_or("", String::as_str);
        let is_enum = !self.idl.enums.is_empty();
        let code = self.file_header(package, true, is_enum) + &body;
        Ok(vec![file(generated_file_name(self.idl, "go"), code)])
    }

    fn file_per_type(&mut self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let mut files = Vec::new();
        for def in &self.idl.enums {
            self.imports = Imports::default();
            self.gen_enum_with_object_api(def)?;
            let needs_imports = def.is_union && self.idl.opts.generate_object_based_api;
            files.extend(self.save_type(&def.def, needs_imports, true));
        }
        for def in &self.idl.structs {
            self.imports = Imports::default();
            self.gen_struct(def)?;
            files.extend(self.save_type(&def.def, true, false));
        }
        Ok(files)
    }

    /// The file of one type, or `None` when there is no code for it.
    fn save_type(
        &mut self,
        def: &Definition,
        needs_imports: bool,
        is_enum: bool,
    ) -> Option<GeneratedFile> {
        let body = std::mem::take(&mut self.code);
        if body.is_empty() {
            return None;
        }
        let namespace = if self.go_namespace.is_empty() {
            &def.namespace
        } else {
            &self.go_namespace
        };
        let package = namespace.last().unwrap_or(&def.name);
        let mut code = self.file_header(package, needs_imports, is_enum) + &body;
        // Strip extra newlines at the end of the file to make it gofmt-clean.
        while code.len() > 2 && code.ends_with("\n\n") {
            code.pop();
        }
        let path = format!(
            "{}{}{}",
            self.namer.directories(namespace),
            self.namer.file_stem(def),
            self.namer.config.filename_extension
        );
        Some(file(path, code))
    }

    /// The package clause and the imports.
    fn file_header(&self, package: &str, needs_imports: bool, is_enum: bool) -> String {
        let mut code = format!(
            "// Code generated by the FlatBuffers compiler. DO NOT EDIT.\n\npackage {package}\n\n"
        );
        if !needs_imports {
            if is_enum {
                code.push_str("import \"strconv\"\n\n");
            }
            if self.imports.math {
                code.push_str("import \"math\"\n\n");
            }
            return code;
        }
        code.push_str("import (\n");
        // Standard imports, in alphabetical order for go fmt.
        if self.imports.bytes {
            code.push_str("\t\"bytes\"\n");
        }
        let runtime = match self.idl.opts.go_import.as_str() {
            "" => "github.com/google/flatbuffers/go",
            import => import,
        };
        code.push_str(&format!("\tflatbuffers \"{runtime}\"\n"));
        if self.imports.math {
            code.push_str("\t\"math\"\n");
        }
        if is_enum {
            code.push_str("\t\"strconv\"\n");
        }
        if !self.imports.namespaces.is_empty() {
            code.push('\n');
        }
        for (namespace, first_type) in &self.imports.namespaces {
            if namespace.is_empty() {
                code.push_str(&format!("\t{first_type} \"{first_type}\"\n"));
            } else {
                code.push_str(&format!(
                    "\t{} \"{}\"\n",
                    self.namer.namespace(namespace),
                    self.import_path(namespace)
                ));
            }
        }
        code.push_str(")\n\n");
        code
    }

    /// The path of the package of a namespace, such as `module/A/B`.
    fn import_path(&self, namespace: &[String]) -> String {
        let directories = self.namer.directories(namespace);
        let path = directories.strip_suffix('/').unwrap_or(&directories);
        match self.idl.opts.go_module_name.as_str() {
            "" => path.to_string(),
            module => format!("{module}/{path}"),
        }
    }

    /// `name`, which belongs to `def`, with its package if that is not the
    /// current one (`WrapInNameSpaceAndTrack`).
    fn wrap_and_track(&mut self, def: &Definition, name: &str) -> String {
        if self.current_namespace == def.namespace {
            return name.to_string();
        }
        self.imports
            .namespaces
            .entry(def.namespace.clone())
            .or_insert_with(|| def.name.clone());
        if def.namespace.is_empty() {
            format!("{}.{name}", def.name)
        } else {
            format!("{}.{name}", self.namer.namespace(&def.namespace))
        }
    }

    /// The table or struct that a type, or its elements, must refer to.
    fn target(&self, owner: &Definition, ty: &Type) -> Result<&'a StructDef, CodeGenError> {
        let idl: &'a Idl<'a> = self.idl;
        idl.type_struct(ty)
            .ok_or_else(|| unsupported(owner, "the member must be a table or a struct"))
    }

    // Enums

    fn gen_enum_with_object_api(&mut self, def: &'a EnumDef) -> Result<(), CodeGenError> {
        if def.def.generated {
            return Ok(());
        }
        self.gen_enum(def);
        if def.is_union && self.idl.opts.generate_object_based_api {
            self.gen_native_union(def)?;
        }
        Ok(())
    }

    fn gen_enum(&mut self, def: &'a EnumDef) {
        self.current_namespace = &def.def.namespace;
        let width = def.vals.iter().map(|val| val.name.len()).max().unwrap_or(0);
        let padding = |val: &EnumVal| " ".repeat(width - val.name.len());
        let name = self.namer.type_(def);

        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        self.code.push_str(&format!(
            "type {name} {}\n\nconst (\n",
            def.underlying_type.base_type.go_type()
        ));
        for val in &def.vals {
            gen_comment(&val.doc_comment, &mut self.code, &COMMENT, "\t");
            self.code.push_str(&format!(
                "\t{} {}{name} = {}\n",
                self.namer.enum_variant(def, val),
                padding(val),
                def.value_text(val)
            ));
        }
        self.code.push_str(&format!(
            ")\n\nvar EnumNames{} = map[{name}]string{{\n",
            def.name()
        ));
        for val in def.distinct_vals() {
            self.code.push_str(&format!(
                "\t{}: {}\"{}\",\n",
                self.namer.enum_variant(def, val),
                padding(val),
                val.name
            ));
        }
        self.code.push_str(&format!(
            "}}\n\nvar EnumValues{name} = map[string]{name}{{\n"
        ));
        for val in &def.vals {
            self.code.push_str(&format!(
                "\t\"{}\": {}{},\n",
                val.name,
                padding(val),
                self.namer.enum_variant(def, val)
            ));
        }
        self.code.push_str(&format!(
            "}}\n\n\
             func (v {name}) String() string {{\n\
             \tif s, ok := EnumNames{name}[v]; ok {{\n\
             \t\treturn s\n\
             \t}}\n\
             \treturn \"{}(\" + strconv.FormatInt(int64(v), 10) + \")\"\n\
             }}\n\n",
            def.name()
        ));
    }

    // Tables and structs

    fn gen_struct(&mut self, def: &'a StructDef) -> Result<(), CodeGenError> {
        if def.def.generated {
            return Ok(());
        }
        self.current_namespace = &def.def.namespace;
        gen_comment(&def.def.doc_comment, &mut self.code, &COMMENT, "");
        if self.idl.opts.generate_object_based_api {
            self.gen_native_struct(def)?;
        }
        self.begin_class(def);
        if !def.fixed {
            self.gen_root_functions(def);
        }
        self.gen_init_and_table(def);
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_struct_accessor(def, field)?;
            self.gen_struct_mutator(def, field);
            // Upstream looks up tables only.
            if !def.fixed && field.key {
                self.gen_key_compare(def, field);
                self.gen_lookup_by_key(def, field);
            }
        }
        if def.fixed {
            self.gen_struct_builder(def)?;
        } else {
            self.gen_table_builders(def);
        }
        Ok(())
    }

    fn begin_class(&mut self, def: &StructDef) {
        let base = if def.fixed { "Struct" } else { "Table" };
        self.code.push_str(&format!(
            "type {} struct {{\n\t_tab flatbuffers.{base}\n}}\n\n",
            self.namer.type_(def)
        ));
    }

    // Types and values

    /// The getter of the runtime for a type, or for the elements of a vector.
    fn getter(&self, ty: &Type) -> String {
        match ty.base_type {
            BaseType::String => "rcv._tab.ByteVector".to_string(),
            BaseType::Union => "rcv._tab.Union".to_string(),
            BaseType::Vector => self.getter(&ty.vector_type()),
            base_type => format!("rcv._tab.Get{}", self.namer.function(base_type.go_type())),
        }
    }

    /// The method name for use with add/put calls.
    fn method(&self, ty: &Type) -> String {
        if ty.base_type.is_scalar() {
            self.namer.method(ty.base_type.go_type())
        } else if self.idl.is_struct(ty) {
            "Struct".to_string()
        } else {
            "UOffsetT".to_string()
        }
    }

    fn type_pointer(&mut self, ty: &Type) -> String {
        match (ty.base_type, self.idl.type_struct(ty)) {
            (BaseType::String, _) => "[]byte".to_string(),
            (BaseType::Vector, _) => self.type_get(&ty.vector_type()),
            (BaseType::Struct, Some(def)) => self.wrap_and_track(&def.def, def.name()),
            _ => "*flatbuffers.Table".to_string(),
        }
    }

    fn enum_type_name(&mut self, def: &EnumDef) -> String {
        let name = self.namer.type_(def);
        self.wrap_and_track(&def.def, &name)
    }

    /// The type of a value; for a vector that of its elements.
    fn type_get(&mut self, ty: &Type) -> String {
        if let Some(def) = self.idl.type_enum(ty) {
            self.enum_type_name(def)
        } else if ty.base_type.is_scalar() {
            ty.base_type.go_type().to_string()
        } else {
            self.type_pointer(ty)
        }
    }

    fn type_name(&mut self, field: &FieldDef) -> String {
        let name = self.type_get(&field.ty);
        if field.is_scalar_optional() {
            format!("*{name}")
        } else {
            name
        }
    }

    fn cast_to_enum(&mut self, ty: &Type, value: &str) -> String {
        if ty.enum_def.is_some() {
            format!("{}({value})", self.type_get(ty))
        } else {
            value.to_string()
        }
    }

    fn cast_to_base_type(&self, ty: &Type, value: &str) -> String {
        if ty.enum_def.is_some() {
            format!("{}({value})", ty.base_type.go_type())
        } else {
            value.to_string()
        }
    }

    /// The default value of a field.
    fn constant(&mut self, field: &FieldDef) -> String {
        if field.is_scalar_optional() {
            return "nil".to_string();
        }
        let base_type = field.ty.base_type;
        let constant = field.constant.as_str();
        if base_type.is_bool() {
            return (constant != "0").to_string();
        }
        let special = match constant {
            _ if !base_type.is_float() => None,
            "nan" | "+nan" | "-nan" => Some("math.NaN()"),
            "inf" | "+inf" | "infinity" | "+infinity" => Some("math.Inf(1)"),
            "-inf" | "-infinity" => Some("math.Inf(-1)"),
            _ => None,
        };
        match special {
            Some(value) => {
                self.imports.math = true;
                format!("{}({value})", base_type.go_type())
            }
            None => constant.to_string(),
        }
    }

    /// The type of a value in the object API.
    fn native_type(&mut self, ty: &Type) -> String {
        let idl = self.idl;
        match ty.base_type {
            BaseType::String => "string".to_string(),
            BaseType::Vector => format!("[]{}", self.native_type(&ty.vector_type())),
            base_type if base_type.is_scalar() => match idl.type_enum(ty) {
                Some(def) => self.enum_type_name(def),
                None => base_type.go_type().to_string(),
            },
            _ => {
                let (def, name) = match (idl.type_struct(ty), idl.type_enum(ty)) {
                    (Some(def), _) => (&def.def, self.namer.object_type(def)),
                    (None, Some(def)) => (&def.def, self.namer.object_type(def)),
                    (None, None) => return String::new(),
                };
                format!("*{}", self.wrap_and_track(def, &name))
            }
        }
    }
}
