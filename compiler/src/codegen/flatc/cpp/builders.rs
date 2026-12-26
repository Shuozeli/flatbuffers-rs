//! Builder classes and `Create...` functions of tables.

use super::super::model::{BaseType, FieldDef, StructDef};
use super::types::{escape, string_literal};
use super::{wrap, CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

fn active(def: &StructDef) -> impl DoubleEndedIterator<Item = &FieldDef> {
    def.fields.iter().filter(|field| !field.deprecated)
}

impl Generator<'_> {
    pub(super) fn gen_builders(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.gen_builder(def)?;
        self.gen_create(def)?;
        if self.std >= CppStandard::Cpp17 {
            self.gen_traits(def);
        }
        let has_copies = active(def).any(|field| field.ty.is_string() || field.ty.is_vector());
        if self.opts.cpp_direct_copy && has_copies {
            self.gen_create_direct(def)?;
        }
        Ok(())
    }

    fn gen_builder(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let builder = self.builder();
        self.code.add(format!(
            "struct {{{{STRUCT_NAME}}}}Builder {{
  typedef {{{{STRUCT_NAME}}}} Table;
  {builder} &fbb_;
  ::flatbuffers::uoffset_t start_;"
        ));
        for field in active(def) {
            let ty = &field.ty;
            let name = self.field_name(field);
            let offset = self.offset_name(field);
            let parameter = self.type_wire(ty, " ", true, field.offset64)?;
            let value = self.underlying_cast(field, false, &name);
            let function = if ty.base_type.is_scalar() {
                let wire = self.type_wire(ty, "", false, field.offset64)?;
                format!("AddElement<{wire}>")
            } else if self.idl.is_struct(ty) {
                "AddStruct".to_string()
            } else {
                "AddOffset".to_string()
            };
            let default = if ty.base_type.is_scalar() && !field.is_scalar_optional() {
                format!(", {}", self.default_constant(field)?)
            } else {
                String::new()
            };
            self.code.add(format!(
                "  void add_{name}({parameter}{name}) {{
    fbb_.{function}({{{{STRUCT_NAME}}}}::{offset}, {value}{default});
  }}"
            ));
        }
        self.code.add(format!(
            "  explicit {{{{STRUCT_NAME}}}}Builder({builder} &_fbb)
        : fbb_(_fbb) {{
    start_ = fbb_.StartTable();
  }}
  ::flatbuffers::Offset<{{{{STRUCT_NAME}}}}> Finish() {{
    const auto end = fbb_.EndTable(start_);
    auto o = ::flatbuffers::Offset<{{{{STRUCT_NAME}}}}>(end);"
        ));
        for field in active(def).filter(|field| field.is_required()) {
            let offset = self.offset_name(field);
            self.code.add(format!(
                "    fbb_.Required(o, {{{{STRUCT_NAME}}}}::{offset});"
            ));
        }
        self.code.add("    return o;\n  }\n};\n");
        Ok(())
    }

    fn gen_create(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let builder = self.builder();
        self.code
            .add("inline ::flatbuffers::Offset<{{STRUCT_NAME}}> Create{{STRUCT_NAME}}(");
        self.code.add(format!("    {builder} &_fbb\\"));
        for field in active(def) {
            self.gen_parameter(field, false)?;
        }
        self.code
            .add(") {\n  {{STRUCT_NAME}}Builder builder_(_fbb);");
        // Large values first, so that they need no padding.
        let sizes: &[usize] = if def.sortbysize { &[8, 4, 2, 1] } else { &[1] };
        for size in sizes {
            for field in active(def).rev() {
                if def.sortbysize && *size != field.ty.base_type.size_of() {
                    continue;
                }
                let name = self.field_name(field);
                self.code.add(if field.is_scalar_optional() {
                    format!("  if({name}) {{ builder_.add_{name}(*{name}); }}")
                } else {
                    format!("  builder_.add_{name}({name});")
                });
            }
        }
        self.code.add("  return builder_.Finish();\n}\n");
        Ok(())
    }

    /// A parameter of a create function; `direct` for one that takes strings
    /// and vectors instead of offsets.
    fn gen_parameter(&mut self, field: &FieldDef, direct: bool) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.field_name(field);
        let (parameter, default) = if direct && ty.is_string() {
            ("const char *".to_string(), "nullptr".to_string())
        } else if direct && ty.is_vector() {
            let element = ty.vector_type();
            let element_name = if self.idl.is_struct(&element) {
                wrap(&self.struct_of(&element)?.def)
            } else {
                self.element_wire(field)?
            };
            // Vectors with a key are sorted in place.
            let constness = if self.type_has_key(&element) {
                ""
            } else {
                "const "
            };
            (
                format!("{constness}std::vector<{element_name}> *"),
                "nullptr".to_string(),
            )
        } else {
            let parameter = if field.is_scalar_optional() {
                self.optional_type(ty) + " "
            } else {
                self.type_wire(ty, " ", true, field.offset64)?
            };
            (parameter, self.default_value(field, false)?)
        };
        self.code
            .add(format!(",\n    {parameter}{name} = {default}\\"));
        Ok(())
    }

    /// The create function that takes strings and vectors.
    fn gen_create_direct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let builder = self.builder();
        self.code
            .add("inline ::flatbuffers::Offset<{{STRUCT_NAME}}> Create{{STRUCT_NAME}}Direct(");
        self.code.add(format!("    {builder} &_fbb\\"));
        for field in active(def) {
            self.gen_parameter(field, true)?;
        }
        self.code.add(") {");
        // 64-bit offsets have to be written before all others.
        let (wide, narrow): (Vec<_>, Vec<_>) = active(def).partition(|field| field.offset64);
        for field in wide.into_iter().chain(narrow) {
            if field.ty.is_string() {
                self.gen_direct_string(field);
            } else if field.ty.is_vector() {
                self.gen_direct_vector(field)?;
            }
        }
        self.gen_create_call(def);
        for field in active(def) {
            let name = self.field_name(field);
            let suffix = if field.ty.is_string() || field.ty.is_vector() {
                "__"
            } else {
                ""
            };
            self.code.add(format!(",\n      {name}{suffix}\\"));
        }
        self.code.add(");\n}\n");
        Ok(())
    }

    /// The call of the other create function, up to its first argument.
    pub(super) fn gen_create_call(&mut self, def: &StructDef) {
        let create = super::wrap_name(&def.def.namespace, "Create");
        let name = escape(def.name());
        self.code
            .add(format!("  return {create}{name}(\n      _fbb\\"));
    }

    fn gen_direct_string(&mut self, field: &FieldDef) {
        let name = self.field_name(field);
        let function = match (field.shared, field.offset64) {
            (true, _) => "CreateSharedString",
            (false, true) => "CreateString<::flatbuffers::Offset64>",
            (false, false) => "CreateString",
        };
        let otherwise = if field.constant == "0" {
            "0".to_string()
        } else {
            format!("_fbb.{function}({})", string_literal(&field.constant))
        };
        self.code.add(format!(
            "  auto {name}__ = {name} ? _fbb.{function}({name}) : {otherwise};"
        ));
    }

    fn gen_direct_vector(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let name = self.field_name(field);
        if let Some(align) = self.vector_force_align(field, &format!("{name}->size()"))? {
            self.code.add(format!("  if ({name}) {{ {align} }}"));
        }
        let function = self.direct_vector_function(field)?;
        let pointer = if self.type_has_key(&field.ty.vector_type()) {
            ""
        } else {
            "*"
        };
        self.code.add(format!(
            "  auto {name}__ = {name} ? _fbb.{function}({pointer}{name}) : 0;"
        ));
        Ok(())
    }

    fn direct_vector_function(&self, field: &FieldDef) -> Text {
        let element = field.ty.vector_type();
        let has_key = self.type_has_key(&element);
        let is_64_bit = field.ty.base_type == BaseType::Vector64;
        if self.idl.is_struct(&element) || has_key {
            let def = self.struct_of(&element)?;
            let name = wrap(&def.def);
            return Ok(if has_key {
                let kind = if def.fixed { "Structs" } else { "Tables" };
                format!("CreateVectorOfSorted{kind}<{name}>")
            } else if is_64_bit {
                "CreateVectorOfStructs64".to_string()
            } else if field.offset64 {
                // A vector with 32-bit sizes behind a 64-bit offset.
                "CreateVectorOfStructs64<::flatbuffers::Vector>".to_string()
            } else {
                format!("CreateVectorOfStructs<{name}>")
            });
        }
        Ok(if is_64_bit {
            "CreateVector64".to_string()
        } else if field.offset64 {
            "CreateVector64<::flatbuffers::Vector>".to_string()
        } else {
            format!("CreateVector<{}>", self.element_wire(field)?)
        })
    }
}
