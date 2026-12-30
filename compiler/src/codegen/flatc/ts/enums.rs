//! Enums and unions.

use super::super::model::{BaseType, EnumDef};
use super::imports::{Imports, TypeId};
use super::types::is_long;
use super::{unexpected_type, Generator};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_enum(
        &self,
        def: &EnumDef,
        id: TypeId,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        Self::gen_doc_comment(&def.def.doc_comment, code, "");
        emit!(code, "export enum {} {{\n", self.namer.type_(def));
        for (index, val) in def.vals.iter().enumerate() {
            if !val.doc_comment.is_empty() {
                if index > 0 {
                    code.push('\n');
                }
                Self::gen_doc_comment(&val.doc_comment, code, "  ");
            }
            // TypeScript has no enums of `bigint`, so these are strings.
            let quote = if is_long(def.underlying_type.base_type) {
                "'"
            } else {
                ""
            };
            let separator = if index + 1 < def.vals.len() { "," } else { "" };
            emit!(
                code,
                "  {} = {quote}{}{quote}{separator}\n",
                self.namer.variant(val),
                def.value_text(val)
            );
        }
        code.push('}');
        if def.is_union {
            self.gen_union_functions(def, id, code, imports)?;
        }
        code.push('\n');
        Ok(())
    }

    /// Upstream `GenUnionConvFunc`.
    fn gen_union_functions(
        &self,
        def: &EnumDef,
        id: TypeId,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let null = self.null;
        let namespace = &def.def.namespace;
        let member_type = self.union_members_type(imports, namespace, def, false)?;
        let result_type = format!("{member_type}|{null}");
        let functions = self.union_functions(&def.def.name);
        let type_name = self.namer.type_(def);
        let enum_type = self.add_import(imports, namespace, id).name;

        emit!(
            code,
            "\n\nexport function {}(\n  type: {type_name},\n  \
             accessor: (obj:{member_type}) => {result_type}\n): {result_type} {{\n",
            functions.single
        );
        self.gen_union_switch(def, &enum_type, "accessor(", code, imports)?;
        emit!(
            code,
            "}}\n\nexport function {}(\n  type: {type_name}, \n  \
             accessor: (index: number, obj:{member_type}) => {result_type}, \n  \
             index: number\n): {result_type} {{\n",
            functions.list
        );
        self.gen_union_switch(def, &enum_type, "accessor(index, ", code, imports)?;
        code.push('}');
        Ok(())
    }

    fn gen_union_switch(
        &self,
        def: &EnumDef,
        enum_type: &str,
        accessor: &str,
        code: &mut String,
        imports: &mut Imports,
    ) -> Result<(), CodeGenError> {
        let null = self.null;
        emit!(code, "  switch({enum_type}[type]) {{\n");
        emit!(code, "    case 'NONE': return {null}; \n");
        for val in def.vals.iter().filter(|val| val.is_non_zero()) {
            emit!(code, "    case '{}': ", self.namer.variant(val));
            match val.union_type.base_type {
                BaseType::String => emit!(code, "return {accessor}'') as string;\n"),
                BaseType::Struct => {
                    let member =
                        self.import_struct(imports, &def.def.namespace, &val.union_type)?;
                    let name = member.name;
                    emit!(code, "return {accessor}new {name}())! as {name};\n");
                }
                // `NONE`, which is 1 with `bit_flags`.
                BaseType::None => code.push('\n'),
                _ => return Err(unexpected_type(&def.def)),
            }
        }
        emit!(code, "    default: return {null};\n  }}\n");
        Ok(())
    }
}
