//! Type stubs (`.pyi`) for `--python-typing`.

use std::collections::{BTreeMap, BTreeSet};

use super::super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::super::namer::IdlNamer;
use super::{file, included_module, is_in_main_file, namer, nested_struct, unsupported, Version};
use crate::codegen::{CodeGenError, GeneratedFile};

const UOFFSET: &str =
    "uoffset: typing.TypeAlias = flatbuffers.number_types.UOffsetTFlags.py_type\n\n";

/// Module and name of the imports of a file. The name is empty when the module
/// itself is imported.
#[derive(Default)]
struct Imports {
    imports: BTreeSet<(String, String)>,
    /// What the file declares, and hence must not import.
    exports: BTreeSet<(String, String)>,
}

impl Imports {
    fn module(&mut self, module: &str) {
        self.name(module, "");
    }

    fn name(&mut self, module: &str, name: &str) {
        self.imports.insert((module.to_string(), name.to_string()));
    }

    fn write(&self, gen_numpy: bool) -> String {
        let mut code = "from __future__ import annotations\n\nimport flatbuffers\n".to_string();
        if gen_numpy {
            code.push_str("import numpy as np\n");
        }
        code.push('\n');
        let mut names_by_module: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (module, name) in self.imports.difference(&self.exports) {
            // "." is the file itself.
            if module == "." {
                continue;
            }
            if !name.is_empty() {
                names_by_module.entry(module).or_default().push(name);
            } else if module != "flatbuffers" {
                code.push_str(&format!("import {module}\n"));
            }
        }
        for (module, names) in names_by_module {
            code.push_str(&format!("from {module} import {}\n", names.join(", ")));
        }
        code
    }
}

pub(super) struct StubGenerator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
    version: Version,
}

impl<'a> StubGenerator<'a> {
    pub(super) fn new(idl: &'a Idl<'a>, version: Version) -> Self {
        Self {
            idl,
            namer: namer(idl, version, ".pyi"),
            version,
        }
    }

    pub(super) fn generate(&self) -> Result<Vec<GeneratedFile>, CodeGenError> {
        let enums = self.idl.enums.iter().filter(|def| !def.def.generated);
        let structs = self.idl.structs.iter().filter(|def| !def.def.generated);
        if self.idl.opts.one_file {
            let mut code = UOFFSET.to_string();
            let mut imports = Imports::default();
            for def in enums {
                self.gen_enum(def, &mut code, &mut imports)?;
            }
            for def in structs {
                self.gen_struct(def, &mut code, &mut imports)?;
            }
            let path = format!(
                "{}{}{}",
                self.idl.file_name,
                self.namer.config.filename_suffix,
                self.namer.config.filename_extension
            );
            return Ok(vec![self.stub_file(path, &code, imports)]);
        }

        let mut files = Vec::new();
        for def in enums {
            let mut code = UOFFSET.to_string();
            let mut imports = Imports::default();
            self.gen_enum(def, &mut code, &mut imports)?;
            files.push(self.stub_file(self.path(&def.def), &code, imports));
        }
        for def in structs {
            let mut code = UOFFSET.to_string();
            let mut imports = Imports::default();
            self.gen_struct(def, &mut code, &mut imports)?;
            files.push(self.stub_file(self.path(&def.def), &code, imports));
        }
        Ok(files)
    }

    fn path(&self, def: &Definition) -> String {
        format!(
            "{}{}{}",
            self.namer.directories(&def.namespace),
            self.namer.file_stem(def),
            self.namer.config.filename_extension
        )
    }

    fn stub_file(&self, path: String, code: &str, mut imports: Imports) -> GeneratedFile {
        imports.module("typing");
        let head = imports.write(self.idl.opts.python_gen_numpy);
        file(path, format!("{head}\n{code}\n"))
    }

    fn module_for(&self, def: &Definition) -> String {
        if !self.idl.opts.one_file {
            self.namer.namespaced_type(def)
        } else if is_in_main_file(self.idl, def) {
            ".".to_string()
        } else {
            included_module(self.idl, def)
        }
    }

    fn target(&self, def: &Definition, ty: &Type) -> Result<&'a StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| unsupported(def, "a table or struct is missing"))
    }

    /// Import the reader class of a table or struct, and return its name.
    fn import_type(&self, def: &StructDef, imports: &mut Imports) -> String {
        let name = self.namer.type_(def);
        imports.name(&self.module_for(&def.def), &name);
        name
    }

    /// Import the object class of a table or struct, and return its name.
    fn import_object_type(&self, def: &StructDef, imports: &mut Imports) -> String {
        let name = self.namer.object_type(def);
        imports.name(&self.module_for(&def.def), &name);
        name
    }

    fn scalar_type(
        &self,
        def: &Definition,
        base_type: BaseType,
    ) -> Result<&'static str, CodeGenError> {
        if base_type.is_bool() {
            Ok("bool")
        } else if base_type.is_integer() {
            Ok("int")
        } else if base_type.is_float() {
            Ok("float")
        } else {
            Err(unsupported(def, "not a scalar"))
        }
    }

    /// All members of a union. `type_name` imports and names each one.
    fn union_type(
        &self,
        def: &EnumDef,
        imports: &mut Imports,
        type_name: impl Fn(&Self, &StructDef, &mut Imports) -> String,
    ) -> Result<String, CodeGenError> {
        let mut types = String::new();
        for val in &def.vals {
            if !types.is_empty() {
                types.push_str(", ");
            }
            match val.union_type.base_type {
                BaseType::Struct => {
                    let target = self.target(&def.def, &val.union_type)?;
                    types.push_str(&type_name(self, target, imports));
                }
                BaseType::String => types.push_str("str"),
                BaseType::None => types.push_str("None"),
                _ => {}
            }
        }
        Ok(format!("typing.Union[{types}]"))
    }

    /// All values of an enum.
    fn enum_type(&self, def: &EnumDef, imports: &mut Imports) -> String {
        let name = self.namer.type_(def);
        imports.name(&self.module_for(&def.def), &name);
        let values: Vec<String> = def
            .vals
            .iter()
            .map(|val| format!("{name}.{}", self.namer.variant(val)))
            .collect();
        format!("typing.Literal[{}]", values.join(", "))
    }

    fn type_of(
        &self,
        def: &Definition,
        ty: &Type,
        imports: &mut Imports,
    ) -> Result<String, CodeGenError> {
        if let Some(enum_def) = self.idl.type_enum(ty) {
            return Ok(self.enum_type(enum_def, imports));
        }
        Ok(match ty.base_type {
            BaseType::Struct => self.import_type(self.target(def, ty)?, imports),
            BaseType::String => "str".to_string(),
            BaseType::Array | BaseType::Vector => {
                format!(
                    "typing.List[{}]",
                    self.type_of(def, &ty.vector_type(), imports)?
                )
            }
            base_type => self.scalar_type(def, base_type)?.to_string(),
        })
    }

    /// The type of a member of an object class, and that of the parameter of
    /// its constructor.
    fn member_types(
        &self,
        field: &FieldDef,
        imports: &mut Imports,
    ) -> Result<(String, String), CodeGenError> {
        let ty = &field.ty;
        let same = |name: String| (name.clone(), name);
        Ok(match ty.base_type {
            base_type if base_type.is_scalar() => {
                let mut name = self.type_of(&field.def, ty, imports)?;
                if field.is_optional() {
                    name.push_str(" | None");
                }
                same(name)
            }
            BaseType::Struct => {
                let name = self.import_object_type(self.target(&field.def, ty)?, imports);
                (format!("{name} | None"), format!("'{name}' | None"))
            }
            BaseType::String => same("str | None".to_string()),
            BaseType::Array | BaseType::Vector => {
                let (name, quote) = match ty.element {
                    BaseType::Struct => {
                        let target = self.target(&field.def, ty)?;
                        (self.import_object_type(target, imports), "'")
                    }
                    _ => (self.type_of(&field.def, &ty.vector_type(), imports)?, ""),
                };
                (
                    format!("typing.List[{name}]"),
                    format!("typing.List[{quote}{name}{quote}] | None"),
                )
            }
            BaseType::Union => {
                let union_def = self
                    .idl
                    .type_enum(ty)
                    .ok_or_else(|| unsupported(&field.def, "the union is missing"))?;
                same(self.union_type(union_def, imports, Self::import_object_type)?)
            }
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        })
    }

    /// The base class where Python 2 has to work.
    fn base_class(&self) -> &'static str {
        if self.version == Version::Python3 {
            ""
        } else {
            "(object)"
        }
    }

    fn gen_object(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let name = self.namer.object_type(def);
        let reader = self.namer.type_(def);
        let variable = self.namer.variable(def);
        let mut members = String::new();
        let mut parameters = String::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let field_name = self.namer.field(field);
            let (member, parameter) = self.member_types(field, imports)?;
            members.push_str(&format!("  {field_name}: {member}\n"));
            parameters.push_str(&format!("    {field_name}: {parameter} = ...,\n"));
        }
        code.push_str(&format!("class {name}{}:\n{members}", self.base_class()));
        code.push_str(&format!(
            "  def __init__(\n    self,\n{parameters}  ) -> None: ...\n"
        ));
        code.push_str(&format!(
            "  @classmethod\n  def InitFromBuf(cls, buf: bytes, pos: int) -> {name}: ...\n"
        ));
        code.push_str(&format!(
            "  @classmethod\n  def InitFromPackedBuf(cls, buf: bytes, pos: int = 0) -> {name}: ...\n"
        ));
        code.push_str(&format!(
            "  @classmethod\n  def InitFromObj(cls, {variable}: {reader}) -> {name}: ...\n"
        ));
        code.push_str(&format!(
            "  def _UnPack(self, {variable}: {reader}) -> None: ...\n"
        ));
        code.push_str("  def Pack(self, builder: flatbuffers.Builder) -> None: ...\n");
        if self.idl.opts.gen_compare {
            code.push_str(&format!("  def __eq__(self, other: {name}) -> bool: ...\n"));
        }
        Ok(())
    }

    fn gen_struct(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let opts = self.idl.opts;
        let name = self.namer.type_(def);
        imports
            .exports
            .insert((self.module_for(&def.def), name.clone()));
        code.push_str(&format!("class {name}{}:\n", self.base_class()));
        if def.fixed {
            code.push_str("  @classmethod\n  def SizeOf(cls) -> int: ...\n\n");
        } else {
            code.push_str(&format!(
                "  @classmethod\n  def GetRootAs(cls, buf: bytes, offset: int = 0) -> {name}: ...\n"
            ));
            if !opts.python_no_type_prefix_suffix {
                code.push_str(&format!(
                    "  @classmethod\n  def GetRootAs{name}(cls, buf: bytes, offset: int = 0) -> {name}: ...\n"
                ));
            }
            if !self.idl.file_identifier.is_empty() {
                code.push_str(&format!(
                    "  @classmethod\n  def {name}BufferHasIdentifier(cls, buf: bytes, offset: int, size_prefixed: bool) -> bool: ...\n"
                ));
            }
        }
        code.push_str("  def Init(self, buf: bytes, pos: int) -> None: ...\n");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_accessor(def, field, code, imports)?;
        }
        if opts.generate_object_based_api {
            self.gen_object(def, code, imports)?;
        }
        if def.fixed {
            self.gen_struct_builder(def, code, imports)
        } else {
            self.gen_table_builder(def, code, imports)
        }
    }

    fn gen_accessor(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let head = format!("  def {}", self.namer.method(field));
        match ty.base_type {
            base_type if base_type.is_scalar() => {
                let result = self.type_of(&field.def, ty, imports)?;
                let none = if field.is_optional() { " | None" } else { "" };
                code.push_str(&format!("{head}(self) -> {result}{none}: ...\n"));
            }
            BaseType::Struct => {
                let name = self.import_type(self.target(&field.def, ty)?, imports);
                code.push_str(&if def.fixed {
                    format!("{head}(self, obj: {name}) -> {name}: ...\n")
                } else {
                    format!("{head}(self) -> {name} | None: ...\n")
                });
            }
            BaseType::String => code.push_str(&format!("{head}(self) -> str | None: ...\n")),
            BaseType::Array | BaseType::Vector => {
                match ty.element {
                    BaseType::Struct => {
                        let name = self.import_type(self.target(&field.def, ty)?, imports);
                        code.push_str(&format!("{head}(self, i: int) -> {name} | None: ...\n"));
                    }
                    BaseType::String => {
                        code.push_str(&format!("{head}(self, i: int) -> str: ...\n"));
                    }
                    _ => {
                        let result = self.type_of(&field.def, ty, imports)?;
                        code.push_str(&format!("{head}(self, i: int) -> {result}: ...\n"));
                        if self.idl.opts.python_gen_numpy {
                            code.push_str(&format!("{head}AsNumpy(self) -> np.ndarray: ...\n"));
                        }
                        if let Some(nested) = nested_struct(self.idl, &self.namer, field) {
                            let name = self.import_type(nested, imports);
                            code.push_str(&format!(
                                "{head}NestedRoot(self) -> {name} | None: ...\n"
                            ));
                        }
                    }
                }
                code.push_str(&format!("{head}Length(self) -> int: ...\n"));
                code.push_str(&format!("{head}IsNone(self) -> bool: ...\n"));
            }
            BaseType::Union => {
                imports.name("flatbuffers", "table");
                code.push_str(&format!("{head}(self) -> table.Table | None: ...\n"));
            }
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        }
        Ok(())
    }

    fn struct_builder_args(
        &self,
        def: &StructDef,
        prefix: &str,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let ty = if field.ty.is_array() {
                field.ty.vector_type()
            } else {
                field.ty
            };
            let name = format!("{prefix}{}", self.namer.field(field));
            if ty.base_type == BaseType::Struct {
                let nested = self.target(&field.def, &ty)?;
                self.struct_builder_args(nested, &format!("{name}_"), code, imports)?;
            } else {
                let annotation = self.type_of(&field.def, &ty, imports)?;
                code.push_str(&format!(", {name}: {annotation}"));
            }
        }
        Ok(())
    }

    fn gen_struct_builder(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        code.push_str(&format!(
            "\ndef Create{}(builder: flatbuffers.Builder",
            self.namer.type_(def)
        ));
        self.struct_builder_args(def, "", code, imports)?;
        code.push_str(") -> uoffset: ...\n");
        Ok(())
    }

    fn gen_table_builder(
        &self,
        def: &StructDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let opts = self.idl.opts;
        let name = self.namer.type_(def);
        let prefix = if opts.python_no_type_prefix_suffix {
            ""
        } else {
            &name
        };
        // Files with a single type also have functions without its name.
        let has_short_names = !opts.one_file && !opts.python_no_type_prefix_suffix;

        let start = "Start(builder: flatbuffers.Builder) -> None: ...\n";
        code.push_str(&format!("def {prefix}{start}"));
        if has_short_names {
            code.push_str(&format!("def {start}"));
        }
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let method = self.namer.method(field);
            let value = if field.is_scalar() {
                self.type_of(&field.def, &field.ty, imports)?
            } else {
                "uoffset".to_string()
            };
            code.push_str(&format!(
                "def {prefix}Add{method}(builder: flatbuffers.Builder, {}: {value}) -> None: ...\n",
                self.namer.variable(field)
            ));
            if !field.ty.is_vector() {
                continue;
            }
            let start = format!(
                "Start{method}Vector(builder: flatbuffers.Builder, num_elems: int) -> uoffset: ...\n"
            );
            code.push_str(&format!("def {prefix}{start}"));
            if has_short_names {
                code.push_str(&format!("def {start}"));
            }
            if nested_struct(self.idl, &self.namer, field).is_some() {
                let make = format!(
                    "Make{method}VectorFromBytes(builder: flatbuffers.Builder, buf: bytes) -> uoffset: ...\n"
                );
                code.push_str(&format!("def {name}{make}"));
                if !opts.one_file {
                    code.push_str(&format!("def {make}"));
                }
            }
            let create = format!(
                "Create{method}Vector(builder: flatbuffers.Builder, data: typing.Iterable[typing.Any]) -> uoffset: ...\n"
            );
            code.push_str(&format!("def {prefix}{create}"));
            if has_short_names {
                code.push_str(&format!("def {create}"));
            }
        }
        let end = "End(builder: flatbuffers.Builder) -> uoffset: ...\n";
        code.push_str(&format!("def {prefix}{end}"));
        if has_short_names {
            code.push_str(&format!("def {end}"));
        }
        Ok(())
    }

    fn gen_enum(
        &self,
        def: &EnumDef,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let name = self.namer.type_(def);
        imports
            .exports
            .insert((self.module_for(&def.def), name.clone()));
        imports.name("typing", "cast");
        let base = if self.version == Version::Python3 {
            imports.name("enum", "IntEnum");
            "IntEnum"
        } else {
            "object"
        };
        code.push_str(&format!("class {name}({base}):\n"));
        let value_type = self.scalar_type(&def.def, def.underlying_type.base_type)?;
        for val in &def.vals {
            code.push_str(&format!(
                "  {} = cast({value_type}, ...)\n",
                self.namer.variant(val)
            ));
        }
        if self.idl.opts.generate_object_based_api && def.is_union {
            imports.name("flatbuffers", "table");
            code.push_str(&format!(
                "def {}Creator(union_type: {}, table: table.Table) -> {}: ...\n",
                self.namer.function(def),
                self.enum_type(def, imports),
                self.union_type(def, imports, Self::import_type)?
            ));
        }
        Ok(())
    }
}
