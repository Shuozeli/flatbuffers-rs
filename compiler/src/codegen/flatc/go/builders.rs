//! Functions that write tables and structs.

use super::super::model::{FieldDef, StructDef};
use super::Generator;
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_struct_builder(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        // The last mutator may not have added an empty line.
        if !self.code.ends_with("\n\n") {
            self.code.push('\n');
        }
        let mut args = String::new();
        self.struct_builder_args(def, "", &mut args)?;
        let mut body = String::new();
        self.struct_builder_body(def, "", &mut body)?;
        self.code.push_str(&format!(
            "func Create{}(builder *flatbuffers.Builder{args}) flatbuffers.UOffsetT {{\n\
             {body}\
             \treturn builder.Offset()\n\
             }}\n",
            def.name()
        ));
        Ok(())
    }

    /// Arguments of a constructor. Those of a nested struct are prefixed with
    /// the name of its field.
    fn struct_builder_args(
        &mut self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            if self.idl.is_struct(&field.ty) {
                let nested = self.target(&field.def, &field.ty)?;
                let prefix = format!("{prefix}{}_", field.name());
                self.struct_builder_args(nested, &prefix, out)?;
            } else {
                let name = self.type_name(field);
                let variable = self.namer.variable(field);
                out.push_str(&format!(", {prefix}{variable} {name}"));
            }
        }
        Ok(())
    }

    fn struct_builder_body(
        &self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        out.push_str(&format!(
            "\tbuilder.Prep({}, {})\n",
            def.minalign, def.bytesize
        ));
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                out.push_str(&format!("\tbuilder.Pad({})\n", field.padding));
            }
            if self.idl.is_struct(&field.ty) {
                let nested = self.target(&field.def, &field.ty)?;
                let prefix = format!("{prefix}{}_", field.name());
                self.struct_builder_body(nested, &prefix, out)?;
            } else {
                let variable = format!("{prefix}{}", self.namer.variable(field));
                out.push_str(&format!(
                    "\tbuilder.Prepend{}({})\n",
                    self.method(&field.ty),
                    self.cast_to_base_type(&field.ty, &variable)
                ));
            }
        }
        Ok(())
    }

    pub(super) fn gen_table_builders(&mut self, def: &StructDef) {
        let name = self.namer.type_(def);
        self.code.push_str(&format!(
            "func {name}Start(builder *flatbuffers.Builder) {{\n\
             \tbuilder.StartObject({})\n\
             }}\n",
            def.fields.len()
        ));
        for (slot, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            self.gen_add_field(&name, field, slot);
            if field.ty.is_vector() {
                let element = field.ty.vector_type();
                self.code.push_str(&format!(
                    "func {name}Start{}Vector(builder *flatbuffers.Builder, numElems int) flatbuffers.UOffsetT {{\n\
                     \treturn builder.StartVector({}, numElems, {})\n\
                     }}\n",
                    self.namer.function(field),
                    self.idl.inline_size(&element),
                    self.idl.inline_alignment(&element)
                ));
            }
        }
        self.code.push_str(&format!(
            "func {name}End(builder *flatbuffers.Builder) flatbuffers.UOffsetT {{\n\
             \treturn builder.EndObject()\n\
             }}\n"
        ));
    }

    fn gen_add_field(&mut self, table: &str, field: &FieldDef, slot: usize) {
        let variable = self.namer.variable(field);
        let (name, value) = if field.is_scalar() {
            (
                self.type_get(&field.ty),
                self.cast_to_base_type(&field.ty, &variable),
            )
        } else {
            (
                "flatbuffers.UOffsetT".to_string(),
                format!("flatbuffers.UOffsetT({variable})"),
            )
        };
        let method = self.method(&field.ty);
        let call = if field.is_scalar_optional() {
            format!("{method}({value})\n\tbuilder.Slot({slot})")
        } else {
            let default = self.constant(field);
            format!("{method}Slot({slot}, {value}, {default})")
        };
        self.code.push_str(&format!(
            "func {table}Add{}(builder *flatbuffers.Builder, {variable} {name}) {{\n\
             \tbuilder.Prepend{call}\n\
             }}\n",
            self.namer.function(field)
        ));
    }
}
