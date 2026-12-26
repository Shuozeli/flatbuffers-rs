//! Structs.

use super::super::model::{FieldDef, StructDef, Type};
use super::super::options::MiniReflect;
use super::types::escape;
use super::{CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

/// The padding members behind a field: their sizes in bits.
fn padding_bits(field: &FieldDef) -> impl Iterator<Item = usize> + '_ {
    (0..4)
        .map(|i| 1_usize << i)
        .filter(|bytes| field.padding & bytes != 0)
        .map(|bytes| bytes * 8)
}

/// Numbers the padding members of a struct.
#[derive(Default)]
struct Padding {
    next: usize,
}

impl Padding {
    /// Apply `text` to the size and the name of every member behind `field`.
    fn members(
        &mut self,
        field: &FieldDef,
        mut text: impl FnMut(usize, String) -> String,
    ) -> Vec<String> {
        padding_bits(field)
            .map(|bits| {
                let name = format!("padding{}__", self.next);
                self.next += 1;
                text(bits, name)
            })
            .collect()
    }

    fn initializers(&mut self, field: &FieldDef) -> Vec<String> {
        self.members(field, |_, name| format!("{name}(0)"))
    }

    /// Statements against warnings about unused members.
    fn uses(&mut self, field: &FieldDef) -> Vec<String> {
        self.members(field, |_, name| format!("    (void){name};"))
    }
}

const INITIALIZER_SEPARATOR: &str = ",\n        ";

impl Generator<'_> {
    pub(super) fn gen_struct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.gen_comment(&def.def.doc_comment, "");
        self.code.set("ALIGN", def.minalign.to_string());
        self.code.set("STRUCT_NAME", escape(def.name()));
        self.code
            .add("FLATBUFFERS_MANUALLY_ALIGNED_STRUCT({{ALIGN}}) {{STRUCT_NAME}} FLATBUFFERS_FINAL_CLASS {\n private:");
        let mut padding = Padding::default();
        for field in &def.fields {
            let ty = self.type_get(&field.ty, " ", "", " ", false)?;
            let length = if field.ty.is_array() {
                format!("[{}]", field.ty.fixed_length)
            } else {
                String::new()
            };
            let name = self.field_name(field);
            self.code.add(format!("  {ty}{name}_{length};"));
            if field.padding != 0 {
                let members = padding.members(field, |bits, name| format!("  int{bits}_t {name};"));
                self.code.add(members.concat());
            }
        }

        self.code.add("\n public:");
        if self.std >= CppStandard::Cpp17 {
            self.code.add("  struct Traits;");
        }
        self.gen_type_table_getter();
        self.gen_qualified_name_getter(def, &escape(def.name()));
        self.gen_struct_default_constructor(def);
        self.gen_struct_constructor(def, false)?;
        if def.fields.iter().any(|field| field.ty.is_array()) {
            self.gen_struct_constructor(def, true)?;
        }
        for field in &def.fields {
            self.gen_struct_field(field)?;
        }
        self.code.set("NATIVE_NAME", escape(def.name()));
        self.gen_operator_new_delete(def);
        if self.opts.cpp_static_reflection {
            self.gen_index_getter(def);
        }
        self.code.add("};");

        self.code.set("STRUCT_BYTE_SIZE", def.bytesize.to_string());
        self.code
            .add("FLATBUFFERS_STRUCT_END({{STRUCT_NAME}}, {{STRUCT_BYTE_SIZE}});");
        if self.opts.gen_compare {
            self.gen_compare_operator(def, "()")?;
        }
        if self.opts.gen_absl_hash {
            self.gen_absl_hash(def);
        }
        self.code.add("");
        if self.std >= CppStandard::Cpp17 {
            self.gen_traits(def);
        }
        Ok(())
    }

    /// Make the type table available through the class.
    pub(super) fn gen_type_table_getter(&mut self) {
        if self.opts.mini_reflect != MiniReflect::None {
            self.code.add(
                "  static const ::flatbuffers::TypeTable *MiniReflectTypeTable() {
    return {{STRUCT_NAME}}TypeTable();
  }",
            );
        }
    }

    fn gen_struct_default_constructor(&mut self, def: &StructDef) {
        let (mut initializers, mut body) = (Vec::new(), Vec::new());
        let (mut initialized, mut used) = (Padding::default(), Padding::default());
        for field in &def.fields {
            let is_scalar = field.ty.base_type.is_scalar();
            let value = if is_scalar { "(0)" } else { "()" };
            initializers.push(format!("{}_{value}", self.field_name(field)));
            initializers.extend(initialized.initializers(field));
            body.extend(used.uses(field));
        }
        self.code.add("  {{STRUCT_NAME}}()");
        if initializers.is_empty() {
            self.code.add("  {}");
            return;
        }
        self.code
            .set("INIT_LIST", initializers.join(INITIALIZER_SEPARATOR));
        self.code.add("      : {{INIT_LIST}} {");
        if !body.is_empty() {
            self.code.add(body.join("\n"));
        }
        self.code.add("  }");
    }

    /// The constructor that takes all fields, with or without the arrays.
    fn gen_struct_constructor(
        &mut self,
        def: &StructDef,
        with_arrays: bool,
    ) -> Result<(), CodeGenError> {
        let (mut arguments, mut initializers) = (Vec::new(), Vec::new());
        let mut padding = Padding::default();
        for field in &def.fields {
            let ty = &field.ty;
            let name = self.field_name(field);
            if !ty.is_array() {
                let ty = self.type_get(ty, " ", "const ", " &", true)?;
                arguments.push(format!("{ty}_{name}"));
            } else if with_arrays {
                arguments.push(format!("{}_{name}", self.type_span(ty)?));
            }
            if ty.base_type.is_scalar() {
                let value = self.underlying_cast(field, false, &format!("_{name}"));
                initializers.push(format!("{name}_(::flatbuffers::EndianScalar({value}))"));
            } else if !ty.is_array() {
                initializers.push(format!("{name}_(_{name})"));
            } else if !with_arrays {
                initializers.push(format!("{name}_()"));
            }
            initializers.extend(padding.initializers(field));
        }
        if arguments.is_empty() {
            return Ok(());
        }
        self.code.set("ARG_LIST", arguments.join(", "));
        self.code
            .set("INIT_LIST", initializers.join(INITIALIZER_SEPARATOR));
        if initializers.is_empty() {
            self.code.add("  {{STRUCT_NAME}}({{ARG_LIST}}) {");
        } else {
            self.code
                .add("  {{STRUCT_NAME}}({{ARG_LIST}})\n      : {{INIT_LIST}} {");
        }
        let mut padding = Padding::default();
        for field in &def.fields {
            if field.ty.is_array() && with_arrays {
                let name = self.field_name(field);
                let (_, get_array) = self.array_type(&field.ty)?;
                self.code.add(format!(
                    "    ::flatbuffers::{get_array}({name}_).CopyFromSpan(_{name});"
                ));
            }
            if field.padding != 0 {
                self.code.add(padding.uses(field).join("\n"));
            }
        }
        self.code.add("  }");
        Ok(())
    }

    fn gen_struct_field(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let is_scalar = ty.base_type.is_scalar();
        let name = self.field_name(field);
        let value = if is_scalar {
            format!("::flatbuffers::EndianScalar({name}_)")
        } else {
            format!("{name}_")
        };
        self.code.set("FIELD_NAME", &name);
        self.code
            .set("FIELD_VALUE", self.underlying_cast(field, true, &value));
        self.gen_comment(&field.def.doc_comment, "  ");
        if ty.is_array() {
            self.gen_array_accessor(ty, false)?;
        } else {
            self.code
                .set("FIELD_TYPE", self.type_get(ty, " ", "const ", " &", true)?);
            self.code.add(
                "  {{FIELD_TYPE}}{{FIELD_NAME}}() const {
    return {{FIELD_VALUE}};
  }",
            );
        }
        if self.opts.mutable_buffer {
            if is_scalar {
                self.code.set("ARG", self.type_basic(ty, true));
                let value = self.underlying_cast(field, false, &format!("_{name}"));
                self.code.set("FIELD_VALUE", value);
                self.code.add(
                    "  void mutate_{{FIELD_NAME}}({{ARG}} _{{FIELD_NAME}}) {
    ::flatbuffers::WriteScalar(&{{FIELD_NAME}}_, {{FIELD_VALUE}});
  }",
                );
            } else if ty.is_array() {
                self.gen_array_accessor(ty, true)?;
            } else {
                self.code
                    .set("FIELD_TYPE", self.type_get(ty, " ", "", " &", true)?);
                self.code.add(
                    "  {{FIELD_TYPE}}mutable_{{FIELD_NAME}}() {
    return {{FIELD_VALUE}};
  }",
                );
            }
        }
        if field.key {
            self.gen_key_methods(field)?;
        }
        Ok(())
    }

    /// The element type of an array, and the function that casts to an array.
    fn array_type(&self, ty: &Type) -> Result<(String, String), CodeGenError> {
        // `Array<bool, N>` would need a specialization, so it is `uint8_t`.
        let is_enum = ty.vector_type().is_enum();
        let element: Text = self.type_get(ty, " ", "", "", is_enum);
        let element = element?;
        let cast = if is_enum {
            format!("CastToArrayOfEnum<{element}>")
        } else {
            "CastToArray".to_string()
        };
        Ok((element, cast))
    }

    fn gen_array_accessor(&mut self, ty: &Type, mutable: bool) -> Result<(), CodeGenError> {
        let (element, cast) = self.array_type(ty)?;
        let array = format!("::flatbuffers::Array<{element}, {}>", ty.fixed_length);
        self.code.add(if mutable {
            format!("  {array} *mutable_{{{{FIELD_NAME}}}}() {{")
        } else {
            format!("  const {array} *{{{{FIELD_NAME}}}}() const {{")
        });
        self.code.add(format!(
            "    return &::flatbuffers::{cast}({{{{FIELD_VALUE}}}});\n  }}"
        ));
        Ok(())
    }

    fn gen_absl_hash(&mut self, def: &StructDef) {
        self.code.add(
            "template <typename H>
inline H AbslHashValue(H h, const {{NATIVE_NAME}} &obj) {",
        );
        let mut arguments = String::new();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let name = self.field_name(field);
            if field.ty.is_array() {
                let (declaration, value) = if self.idl.is_struct(&field.ty.vector_type()) {
                    ("const auto*", "*element")
                } else {
                    ("auto", "element")
                };
                self.code.add(format!(
                    "  for ({declaration} element : *obj.{name}()) {{
    h = H::combine(std::move(h), {value});
  }}"
                ));
            } else {
                arguments.push_str(&format!(", obj.{name}()"));
            }
        }
        self.code
            .add(format!("  return H::combine(std::move(h){arguments});\n}}"));
    }
}
