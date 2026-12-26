//! Comparison functions of `key` fields.

use super::super::model::{FieldDef, StructDef};
use super::Generator;
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn gen_key_methods(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let is_struct = self.idl.is_struct(ty);
        self.code
            .add("  bool KeyCompareLessThan(const {{STRUCT_NAME}} * const o) const {");
        self.code.add(if ty.is_string() {
            "    return *{{FIELD_NAME}}() < *o->{{FIELD_NAME}}();"
        } else if ty.is_array() || is_struct {
            "    return KeyCompareWithValue(o->{{FIELD_NAME}}()) < 0;"
        } else {
            "    return {{FIELD_NAME}}() < o->{{FIELD_NAME}}();"
        });
        self.code.add("  }");

        if ty.is_string() {
            self.code.add(
                "  int KeyCompareWithValue(const char *_{{FIELD_NAME}}) const {
    return strcmp({{FIELD_NAME}}()->c_str(), _{{FIELD_NAME}});
  }
  template<typename StringType>
  int KeyCompareWithValue(const StringType& _{{FIELD_NAME}}) const {
    if ({{FIELD_NAME}}()->c_str() < _{{FIELD_NAME}}) return -1;
    if (_{{FIELD_NAME}} < {{FIELD_NAME}}()->c_str()) return 1;
    return 0;",
            );
        } else if ty.is_array() {
            self.gen_array_key(field)?;
        } else if is_struct {
            self.code
                .set("INPUT_TYPE", self.type_get(ty, "", "", "", false)?);
            self.code.add(
                "  int KeyCompareWithValue(const {{INPUT_TYPE}} &_{{FIELD_NAME}}) const {
    const auto &lhs_{{FIELD_NAME}} = {{FIELD_NAME}}();
    const auto &rhs_{{FIELD_NAME}} = _{{FIELD_NAME}};",
            );
            self.gen_key_struct(field, self.struct_of(ty)?, 4)?;
            self.code.add("    return 0;");
        } else {
            let key_type = if self.scoped_enums && ty.enum_def.is_some() {
                self.type_get(ty, " ", "const ", " *", true)?
            } else {
                self.type_basic(ty, false)
            };
            self.code.set("KEY_TYPE", key_type);
            self.code.add(
                "  int KeyCompareWithValue({{KEY_TYPE}} _{{FIELD_NAME}}) const {
    return static_cast<int>({{FIELD_NAME}}() > _{{FIELD_NAME}}) - static_cast<int>({{FIELD_NAME}}() < _{{FIELD_NAME}});",
            );
        }
        self.code.add("  }");
        Ok(())
    }

    fn gen_array_key(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        let input_type = format!(
            "::flatbuffers::Array<{}, {}>",
            self.type_get(&element, "", "", "", false)?,
            element.fixed_length
        );
        self.code.set("INPUT_TYPE", input_type);
        self.code.add(
            "  int KeyCompareWithValue(const {{INPUT_TYPE}} *_{{FIELD_NAME}}) const {
    const {{INPUT_TYPE}} *curr_{{FIELD_NAME}} = {{FIELD_NAME}}();
    for (::flatbuffers::uoffset_t i = 0; i < curr_{{FIELD_NAME}}->size(); i++) {",
        );
        if element.base_type.is_scalar() {
            self.code.add(
                "      const auto lhs = curr_{{FIELD_NAME}}->Get(i);
      const auto rhs = _{{FIELD_NAME}}->Get(i);
      if (lhs != rhs)
        return static_cast<int>(lhs > rhs) - static_cast<int>(lhs < rhs);",
            );
        } else {
            self.code.add(
                "      const auto &lhs_{{FIELD_NAME}} = *(curr_{{FIELD_NAME}}->Get(i));
      const auto &rhs_{{FIELD_NAME}} = *(_{{FIELD_NAME}}->Get(i));",
            );
            self.gen_key_struct(field, self.struct_of(&element)?, 6)?;
        }
        self.code.add("    }\n    return 0;");
        Ok(())
    }

    /// Compare the variables `lhs_<field>` and `rhs_<field>` of type `def`.
    fn gen_key_struct(
        &mut self,
        field: &FieldDef,
        def: &StructDef,
        indent: usize,
    ) -> Result<(), CodeGenError> {
        let name = self.field_name(field);
        self.gen_struct_comparator(def, indent, &format!("lhs_{name}"), &format!("rhs_{name}"))
    }

    fn gen_struct_comparator(
        &mut self,
        def: &StructDef,
        indent: usize,
        lhs_prefix: &str,
        rhs_prefix: &str,
    ) -> Result<(), CodeGenError> {
        // A nested call changes these keys for the rest of this struct, which
        // upstream does, too.
        self.code.set("LHS_PREFIX", lhs_prefix);
        self.code.set("RHS_PREFIX", rhs_prefix);
        let space = " ".repeat(indent);
        for field in &def.fields {
            let name = self.field_name(field);
            let lhs = format!("{lhs_prefix}_{name}");
            let rhs = format!("{rhs_prefix}_{name}");
            self.code.set("CURR_FIELD_NAME", &name);
            self.code.set("LHS", &lhs);
            self.code.set("RHS", &rhs);
            if field.key {
                for line in [
                    "const auto {{RHS}} = {{RHS_PREFIX}}.{{CURR_FIELD_NAME}}();",
                    "const auto {{CURR_FIELD_NAME}}_compare_result = {{LHS_PREFIX}}.KeyCompareWithValue({{RHS}});",
                    "if ({{CURR_FIELD_NAME}}_compare_result != 0)",
                    "  return {{CURR_FIELD_NAME}}_compare_result;",
                ] {
                    self.code.add(format!("{space}{line}"));
                }
                continue;
            }
            for line in [
                "const auto {{LHS}} = {{LHS_PREFIX}}.{{CURR_FIELD_NAME}}();",
                "const auto {{RHS}} = {{RHS_PREFIX}}.{{CURR_FIELD_NAME}}();",
            ] {
                self.code.add(format!("{space}{line}"));
            }
            let ty = &field.ty;
            if ty.base_type.is_scalar() {
                self.code.add(format!("{space}if ({lhs} != {rhs})"));
                self.code.add(format!(
                    "{space}  return static_cast<int>({lhs} > {rhs}) - static_cast<int>({lhs} < {rhs});"
                ));
            } else if ty.is_array() {
                let element = ty.vector_type();
                self.code.add(format!(
                    "{space}for (::flatbuffers::uoffset_t i = 0; i < {lhs}->size(); i++) {{
{space}  const auto {lhs}_elem = {lhs}->Get(i);
{space}  const auto {rhs}_elem = {rhs}->Get(i);"
                ));
                if element.base_type.is_scalar() {
                    self.code.add(format!(
                        "{space}  if ({lhs}_elem != {rhs}_elem)
{space}    return static_cast<int>({lhs}_elem > {rhs}_elem) - static_cast<int>({lhs}_elem < {rhs}_elem);"
                    ));
                } else {
                    self.gen_struct_comparator(
                        self.struct_of(&element)?,
                        indent + 2,
                        &format!("{lhs}_elem"),
                        &format!("{rhs}_elem"),
                    )?;
                }
                self.code.add(format!("{space}}}"));
            } else {
                self.gen_struct_comparator(self.struct_of(ty)?, indent, &lhs, &rhs)?;
            }
        }
        Ok(())
    }
}
