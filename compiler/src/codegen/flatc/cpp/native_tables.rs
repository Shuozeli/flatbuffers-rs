//! Classes of the object API.

use super::super::model::{BaseType, FieldDef, StructDef};
use super::types::{escape, is_pointer_vector};
use super::{CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

const LIST_SEPARATOR: &str = ",\n        ";

/// Whether a field has a member: discriminators are part of the union.
fn has_member(field: &FieldDef) -> bool {
    !field.deprecated && !is_discriminator(field)
}

/// A union discriminator or a vector of them.
fn is_discriminator(field: &FieldDef) -> bool {
    field.ty.base_type == BaseType::UType
        || (field.ty.is_vector() && field.ty.element == BaseType::UType)
}

impl Generator<'_> {
    pub(super) fn gen_native_table(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let native_name = self.native_name(def);
        self.code.set("STRUCT_NAME", escape(def.name()));
        self.code.set("NATIVE_NAME", &native_name);
        self.code.add(
            "struct {{NATIVE_NAME}} : public ::flatbuffers::NativeTable {
  typedef {{STRUCT_NAME}} TableType;",
        );
        self.gen_qualified_name_getter(def, &native_name);
        for field in def.fields.iter().filter(|field| has_member(field)) {
            self.gen_member(field)?;
        }
        self.gen_operator_new_delete(def);
        self.gen_default_constructor(def)?;
        if self.has_copy_constructor(def) {
            self.code.add(
                "  {{NATIVE_NAME}}(const {{NATIVE_NAME}} &o);
  {{NATIVE_NAME}}({{NATIVE_NAME}}&&) FLATBUFFERS_NOEXCEPT = default;
  {{NATIVE_NAME}} &operator=({{NATIVE_NAME}} o) FLATBUFFERS_NOEXCEPT;",
            );
        }
        self.code.add("};\n");
        Ok(())
    }

    fn gen_member(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let full_type = match field.def.attributes.lookup("cpp_type") {
            Some(cpp_type) => {
                let pointer = self.native_ptr(cpp_type, Some(field), false);
                if ty.is_vector() {
                    format!("std::vector<{pointer}> ")
                } else {
                    pointer
                }
            }
            None => self.type_native(ty, false, field, false)? + " ",
        };
        let native_default = field.def.attributes.lookup("native_default");
        let initializer = if self.std < CppStandard::Cpp11 {
            String::new()
        } else if ty.base_type.is_scalar() {
            let value = match native_default {
                Some(value) => value.to_string(),
                None => self.default_value(field, true)?,
            };
            format!(" = {value}")
        } else {
            match native_default.filter(|_| self.idl.is_struct(ty)) {
                Some(value) => format!(" = {value}"),
                None => "{}".to_string(),
            }
        };
        self.code.set("FIELD_TYPE", full_type);
        self.code.set("FIELD_NAME", self.field_name(field));
        self.code.set("FIELD_DI", initializer);
        self.code.add("  {{FIELD_TYPE}}{{FIELD_NAME}}{{FIELD_DI}};");
        Ok(())
    }

    /// Whether the member for a table, struct or vector field holds pointers.
    fn holds_pointer(&self, field: &FieldDef) -> bool {
        let attributes = &field.def.attributes;
        let has_smart_pointer = attributes.has("cpp_type") && self.ptr_type(Some(field)) != "naked";
        if field.ty.is_vector() {
            is_pointer_vector(self, field) || has_smart_pointer
        } else {
            !(self.idl.is_struct(&field.ty) && field.native_inline) || has_smart_pointer
        }
    }

    /// Whether the implicit copy operations would not work, because of members
    /// that are pointers.
    fn needs_copy_constructor(&self, def: &StructDef) -> bool {
        def.fields
            .iter()
            .filter(|field| has_member(field))
            .filter(|field| field.ty.base_type == BaseType::Struct || field.ty.is_vector())
            .any(|field| self.holds_pointer(field))
    }

    fn has_copy_constructor(&self, def: &StructDef) -> bool {
        self.std >= CppStandard::Cpp11 && self.needs_copy_constructor(def)
    }

    /// Since C++11 members have initializers, and a type without constructor
    /// allows aggregate initialization.
    fn gen_default_constructor(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        if self.std >= CppStandard::Cpp11 {
            if self.needs_copy_constructor(def) {
                self.code.add("  {{NATIVE_NAME}}() = default;");
            }
            return Ok(());
        }
        let mut initializers = Vec::new();
        for field in &def.fields {
            if field.deprecated || field.ty.base_type == BaseType::UType {
                continue;
            }
            let attributes = &field.def.attributes;
            let native_default = attributes.lookup("native_default").map(str::to_string);
            let value = if field.is_scalar() {
                Some(match native_default {
                    Some(value) => value,
                    None => self.default_value(field, true)?,
                })
            } else if field.ty.base_type == BaseType::Struct {
                native_default.filter(|_| self.idl.is_struct(&field.ty))
            } else if attributes.has("cpp_type") && !field.ty.is_vector() {
                Some("0".to_string())
            } else {
                None
            };
            if let Some(value) = value {
                initializers.push(format!("{}({value})", self.field_name(field)));
            }
        }
        let list = initializer_list(&initializers);
        self.code.set("INIT_LIST", list);
        self.code.add("  {{NATIVE_NAME}}(){{INIT_LIST}} {\n  }");
        Ok(())
    }

    pub(super) fn gen_copy_definitions(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        if !self.has_copy_constructor(def) {
            return Ok(());
        }
        let mut initializers = Vec::new();
        let mut vector_copies = String::new();
        let mut swaps = Vec::new();
        for field in def.fields.iter().filter(|field| has_member(field)) {
            let ty = &field.ty;
            let name = self.field_name(field);
            swaps.push(format!("  std::swap({name}, o.{name});"));
            let is_pointer =
                (ty.base_type == BaseType::Struct || ty.is_vector()) && self.holds_pointer(field);
            if !is_pointer {
                initializers.push(format!("{name}(o.{name})"));
            } else if ty.is_vector() {
                let pointee = self.pointee(field)?;
                vector_copies.push_str(&format!(
                    "  {name}.reserve(o.{name}.size());
  for (const auto &{name}_ : o.{name}) {{ {name}.emplace_back(({name}_) ? new {pointee}(*{name}_) : nullptr); }}
"
                ));
            } else {
                let pointee = self.pointee(field)?;
                initializers.push(format!(
                    "{name}((o.{name}) ? new {pointee}(*o.{name}) : nullptr)"
                ));
            }
        }
        self.code.set("NATIVE_NAME", self.native_name(def));
        self.code.set("INIT_LIST", initializer_list(&initializers));
        self.code.set("VEC_COPY", vector_copies);
        self.code.set("SWAPS", swaps.join("\n"));
        self.code.add(
            "inline {{NATIVE_NAME}}::{{NATIVE_NAME}}(const {{NATIVE_NAME}} &o){{INIT_LIST}} {
{{VEC_COPY}}}

inline {{NATIVE_NAME}} &{{NATIVE_NAME}}::operator=({{NATIVE_NAME}} o) FLATBUFFERS_NOEXCEPT {
{{SWAPS}}
  return *this;
}
",
        );
        Ok(())
    }

    /// The type that the pointers of a member point to.
    fn pointee(&self, field: &FieldDef) -> Text {
        if let Some(cpp_type) = field.def.attributes.lookup("cpp_type") {
            return Ok(cpp_type.to_string());
        }
        if field.ty.is_vector() {
            self.type_native(&field.ty.vector_type(), true, field, true)
        } else {
            self.type_native(&field.ty, false, field, true)
        }
    }

    pub(super) fn gen_operator_new_delete(&mut self, def: &StructDef) {
        if let Some(allocator) = def.def.attributes.lookup("native_custom_alloc") {
            self.code.add(format!(
                "  inline void *operator new (std::size_t count) {{
    return {allocator}<{{{{NATIVE_NAME}}}}>().allocate(count / sizeof({{{{NATIVE_NAME}}}}));
  }}
  inline void operator delete (void *ptr) {{
    return {allocator}<{{{{NATIVE_NAME}}}}>().deallocate(static_cast<{{{{NATIVE_NAME}}}}*>(ptr),1);
  }}"
            ));
        }
    }

    /// `==` and `!=` for a struct, or for the object API type of a table.
    /// `accessor_suffix` is `()` if members are read with functions.
    pub(super) fn gen_compare_operator(
        &mut self,
        def: &StructDef,
        accessor_suffix: &str,
    ) -> Result<(), CodeGenError> {
        if def.def.attributes.has("native_type") {
            return Ok(());
        }
        let mut comparisons = Vec::new();
        for field in def.fields.iter().filter(|field| has_member(field)) {
            let ty = &field.ty;
            let name = self.field_name(field);
            let lhs = format!("lhs.{name}{accessor_suffix}");
            let rhs = format!("rhs.{name}{accessor_suffix}");
            let is_value = def.fixed || field.native_inline || ty.base_type != BaseType::Struct;
            comparisons.push(if !is_value {
                // Compare what the pointers point to. Null differs from empty.
                format!("(({lhs} == {rhs}) || ({lhs} && {rhs} && *{lhs} == *{rhs}))")
            } else if is_pointer_vector(self, field) {
                let element = self.type_native(&ty.vector_type(), true, field, false)?;
                format!("({lhs}.size() == {rhs}.size() && std::equal({lhs}.cbegin(), {lhs}.cend(), {rhs}.cbegin(), []({element} const &a, {element} const &b) {{ return (a == b) || (a && b && *a == *b); }}))")
            } else if ty.is_array() {
                format!("(*{lhs} == *{rhs})")
            } else {
                format!("({lhs} == {rhs})")
            });
        }
        // Without fields the parameters have no name, because they are unused.
        let (lhs, rhs, body) = if comparisons.is_empty() {
            ("", "", "  return true;".to_string())
        } else {
            let all = comparisons.join(" &&\n      ");
            ("lhs", "rhs", format!("  return\n      {all};"))
        };
        self.code.set("CMP_OP", body);
        self.code.set("CMP_LHS", lhs);
        self.code.set("CMP_RHS", rhs);
        self.code.add(
            "
inline bool operator==(const {{NATIVE_NAME}} &{{CMP_LHS}}, const {{NATIVE_NAME}} &{{CMP_RHS}}) {
{{CMP_OP}}
}

inline bool operator!=(const {{NATIVE_NAME}} &lhs, const {{NATIVE_NAME}} &rhs) {
    return !(lhs == rhs);
}
",
        );
        Ok(())
    }
}

fn initializer_list(initializers: &[String]) -> String {
    if initializers.is_empty() {
        String::new()
    } else {
        format!("\n      : {}", initializers.join(LIST_SEPARATOR))
    }
}
