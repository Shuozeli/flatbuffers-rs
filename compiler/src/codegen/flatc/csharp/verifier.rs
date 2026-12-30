//! Verifier classes of tables and unions.

use super::{escape, unsupported, Generator};
use crate::codegen::flatc::model::{BaseType, EnumDef, FieldDef, StructDef};
use crate::codegen::flatc::text::{convert_snake, Case};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_table_verifier(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        emit!(code, "\nstatic public class {}Verify\n{{\n", def.name());
        code.push_str(
            "  static public bool Verify(Google.FlatBuffers.Verifier verifier, uint tablePos)\n  {\n",
        );
        code.push_str("    return verifier.VerifyTableStart(tablePos)\n");
        for field in super::live_fields(def) {
            if let Some(call) = self.verify_call(field)? {
                emit!(code, "      && verifier.{call})\n");
            }
        }
        code.push_str("      && verifier.VerifyTableEnd(tablePos);\n  }\n}\n");
        Ok(())
    }

    /// The call that verifies a field, without its closing parenthesis.
    /// Upstream has none for vectors of unions.
    fn verify_call(&self, field: &FieldDef) -> Result<Option<String>, CodeGenError> {
        let ty = &field.ty;
        let type_name = self.type_get(ty)?;
        let required = field.is_required();
        let position = format!(
            "tablePos, {} /*{}*/",
            field.offset,
            convert_snake(field.name(), Case::UpperCamel)
        );
        if field.is_scalar() || self.idl.is_struct(ty) {
            return Ok(Some(format!(
                "VerifyField({position}, {} /*{type_name}*/, {}, {required}",
                self.idl.inline_size(ty),
                self.idl.inline_alignment(ty)
            )));
        }
        let element = ty.vector_type();
        Ok(Some(match ty.base_type {
            BaseType::Union => {
                // The discriminator is always the previous field.
                format!(
                    "VerifyUnion(tablePos, {}, {} /*{}*/, {}Verify.Verify, {required}",
                    field.offset.saturating_sub(2),
                    field.offset,
                    convert_snake(field.name(), Case::UpperCamel),
                    self.namespaced_name(&self.enum_of(ty)?.def)
                )
            }
            BaseType::Struct => {
                format!("VerifyTable({position}, {type_name}Verify.Verify, {required}")
            }
            BaseType::String => format!("VerifyString({position}, {required}"),
            BaseType::Vector => match element.base_type {
                BaseType::Union => return Ok(None),
                BaseType::String => format!("VerifyVectorOfStrings({position}, {required}"),
                BaseType::Struct if !self.idl.is_struct(&element) => {
                    format!("VerifyVectorOfTables({position}, {type_name}Verify.Verify, {required}")
                }
                _ => match field.nested_flatbuffer {
                    Some(id) => format!(
                        "VerifyNestedBuffer({position}, {}Verify.Verify, {required}",
                        self.namespaced_name(&self.idl.struct_def(id).def)
                    ),
                    None if field.flexbuffer => {
                        format!("VerifyNestedBuffer({position}, null, {required}")
                    }
                    None => format!(
                        "VerifyVectorOfData({position}, {} /*{type_name}*/, {required}",
                        self.idl.inline_size(&element)
                    ),
                },
            },
            _ => return Err(unsupported(&field.def, "unsupported field type")),
        }))
    }

    pub(super) fn gen_union_verifier(
        &self,
        def: &EnumDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let name = def.name();
        emit!(code, "\n\nstatic public class {name}Verify\n{{\n");
        code.push_str(
            "  static public bool Verify(Google.FlatBuffers.Verifier verifier, byte typeId, uint tablePos)\n  {\n",
        );
        code.push_str("    bool result = true;\n");
        emit!(code, "    switch(({name})typeId)\n    {{\n");
        for val in def.vals.iter().filter(|val| val.is_non_zero()) {
            let ty = &val.union_type;
            emit!(code, "      case {}.{}:\n", escape(name), escape(&val.name));
            match ty.base_type {
                BaseType::String => {
                    code.push_str("       result = verifier.VerifyUnionString(tablePos);\n");
                }
                BaseType::Struct if self.idl.is_struct(ty) => emit!(
                    code,
                    "        result = verifier.VerifyUnionData(tablePos, {}, {});\n",
                    self.idl.inline_size(ty),
                    self.idl.inline_alignment(ty)
                ),
                BaseType::Struct => emit!(
                    code,
                    "        result = {}Verify.Verify(verifier, tablePos);\n",
                    self.type_get(ty)?
                ),
                // `NONE`, which is 1 with `bit_flags`.
                BaseType::None => {
                    code.push('\n');
                    continue;
                }
                _ => return Err(unsupported(&def.def, "unsupported union member")),
            }
            code.push_str("        break;\n");
        }
        code.push_str("      default: result = true;\n        break;\n    }\n");
        code.push_str("    return result;\n  }\n}\n\n");
        Ok(())
    }
}
