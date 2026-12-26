//! Accessor classes of tables.

use super::super::model::{BaseType, FieldDef, StructDef};
use super::enums::is_none;
use super::types::{escape, string_literal};
use super::{wrap, wrap_name, CppStandard, Generator};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    /// The accessors, the builder and the create functions of a table.
    pub(super) fn gen_table(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let has_object_api = self.opts.generate_object_based_api;
        if has_object_api && !def.def.attributes.has("native_type") {
            self.gen_native_table(def)?;
        }
        self.gen_comment(&def.def.doc_comment, "");
        let name = escape(def.name());
        self.code.set("NATIVE_NAME", self.native_name(def));
        self.code.set("STRUCT_NAME", &name);
        self.code
            .add("struct {{STRUCT_NAME}} FLATBUFFERS_FINAL_CLASS : private ::flatbuffers::Table {");
        if has_object_api {
            self.code.add("  typedef {{NATIVE_NAME}} NativeTableType;");
        }
        self.code.add("  typedef {{STRUCT_NAME}}Builder Builder;");
        if let Some(root) = self
            .idl
            .root()
            .filter(|_| self.opts.binary_schema_gen_embed)
        {
            self.code.add(format!(
                "  typedef {}BinarySchema BinarySchema;",
                wrap(&root.def)
            ));
        }
        if self.std >= CppStandard::Cpp17 {
            self.code.add("  struct Traits;");
        }
        self.gen_type_table_getter();
        self.gen_qualified_name_getter(def, &name);
        self.gen_vtable_offsets(def);
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_table_field(field)?;
        }
        if self.opts.cpp_static_reflection {
            self.gen_index_getter(def);
        }
        self.code.add(
            "  template <bool B = false>
  bool Verify(::flatbuffers::VerifierTemplate<B> &verifier) const {
    return VerifyTableStart(verifier)\\",
        );
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.gen_verify_call(field)?;
        }
        self.code.add(" &&\n           verifier.EndTable();\n  }");
        if has_object_api {
            for signature in [
                self.table_unpack_signature(def, true),
                self.table_unpack_to_signature(def, true),
                self.table_pack_signature(def, true),
            ] {
                self.code.add(format!("  {signature};"));
            }
        }
        self.code.add("};\n");
        self.gen_union_specializations(def)?;
        self.gen_builders(def)?;
        if has_object_api {
            self.code
                .add(self.table_create_signature(def, true) + ";\n");
        }
        Ok(())
    }

    fn gen_vtable_offsets(&mut self, def: &StructDef) {
        if def.fields.is_empty() {
            return;
        }
        self.code
            .add("  enum FlatBuffersVTableOffset FLATBUFFERS_VTABLE_UNDERLYING_TYPE {");
        // Old versions of gcc complain about a comma after the last one.
        let offsets: Vec<_> = def
            .fields
            .iter()
            .filter(|field| !field.deprecated)
            .map(|field| format!("    {} = {}", self.offset_name(field), field.offset))
            .collect();
        self.code.add(offsets.join(",\n") + "\n  };");
    }

    /// `GetFullyQualifiedName()` of `--gen-name-strings`.
    pub(super) fn gen_qualified_name_getter(&mut self, def: &StructDef, name: &str) {
        if !self.opts.generate_name_strings {
            return;
        }
        let mut full_name = def.def.namespace.join(".");
        if !full_name.is_empty() {
            full_name.push('.');
        }
        self.code.set("NAME", full_name + name);
        self.code.add(
            "  static FLATBUFFERS_CONSTEXPR_CPP11 const char *GetFullyQualifiedName() {
    return \"{{NAME}}\";
  }",
        );
    }

    /// The accessors of one field.
    fn gen_table_field(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        self.code.set("FIELD_NAME", self.field_name(field));
        self.gen_table_field_getter(field)?;
        if self.opts.mutable_buffer {
            self.gen_table_field_setter(field)?;
        }
        if let Some(name) = self.nested_flatbuffer_name(field) {
            self.code.set("CPP_NAME", name);
            self.code.add(
                "  const {{CPP_NAME}} *{{FIELD_NAME}}_nested_root() const {
    const auto _f = {{FIELD_NAME}}();
    return _f ? ::flatbuffers::GetRoot<{{CPP_NAME}}>(_f->Data())
              : nullptr;
  }",
            );
        }
        if field.flexbuffer {
            self.code.add(
                "  flexbuffers::Reference {{FIELD_NAME}}_flexbuffer_root() const {
    const auto _f = {{FIELD_NAME}}();
    return _f ? flexbuffers::GetRoot(_f->Data(), _f->size())
              : flexbuffers::Reference();
  }",
            );
        }
        if field.key {
            self.gen_key_methods(field)?;
        }
        Ok(())
    }

    fn gen_table_field_getter(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let offset = self.offset_name(field);
        self.gen_comment(&field.def.doc_comment, "  ");
        if field.is_scalar_optional() {
            let wire = self.type_basic(ty, false);
            let face = self.type_basic(ty, true);
            self.code.set("FIELD_TYPE", self.optional_type(ty));
            self.code.add(format!(
                "  {{{{FIELD_TYPE}}}} {{{{FIELD_NAME}}}}() const {{
    return GetOptional<{wire}, {face}>({offset});
  }}"
            ));
            return Ok(());
        }
        let wire = self.type_get(ty, "", "const ", " *", false)?;
        let call = if ty.base_type.is_scalar() {
            let default = self.default_constant(field)?;
            format!("GetField<{wire}>({offset}, {default})")
        } else {
            format!("{}<{wire}>({offset})", self.pointer_getter(field))
        };
        let nullable = self.nullable();
        let after_pointer = format!(" *{nullable}");
        self.code.set(
            "FIELD_TYPE",
            self.type_get(ty, " ", "const ", &after_pointer, true)?,
        );
        self.code
            .set("FIELD_VALUE", self.underlying_cast(field, true, &call));
        self.code.set("NULLABLE_EXT", nullable);
        self.code.add("  {{FIELD_TYPE}}{{FIELD_NAME}}() const {");
        if ty.is_vector() && field.constant == "[]" {
            let call = self.vector_or_empty(field, "GetVectorPointer")?;
            self.code.add(format!("    return {call};"));
        } else if ty.is_string() && field.constant != "0" {
            let text = string_literal(&field.constant);
            let length = field.constant.len();
            self.code.add(format!(
                "    auto* ptr = {{{{FIELD_VALUE}}}};
    if (ptr) return ptr;
    static const struct {{ uint32_t len; const char s[{}]; }} bfbs_string = {{ {length}, {text} }};
    return reinterpret_cast<const ::flatbuffers::String  *>(&bfbs_string);",
                length + 1
            ));
        } else {
            self.code.add("    return {{FIELD_VALUE}};");
        }
        self.code.add("  }");
        if ty.base_type == BaseType::Union {
            self.gen_union_as_getters(field, false)?;
        }
        Ok(())
    }

    /// The function of `::flatbuffers::Table` for a field that is no scalar.
    fn pointer_getter(&self, field: &FieldDef) -> &'static str {
        if self.idl.is_struct(&field.ty) {
            "GetStruct"
        } else if field.offset64 {
            "GetPointer64"
        } else {
            "GetPointer"
        }
    }

    /// The call that reads a vector whose default is an empty vector.
    fn vector_or_empty(&self, field: &FieldDef, function: &str) -> super::Text {
        let element = self.element_wire(field)?;
        let width = if field.offset64 { "64" } else { "" };
        Ok(format!(
            "{function}{width}OrEmpty<{element}{}>({})",
            size_argument(field),
            self.offset_name(field)
        ))
    }

    /// `x_as_Member()` or `mutable_x_as_Member()` accessors of a union field.
    fn gen_union_as_getters(
        &mut self,
        field: &FieldDef,
        is_mutable: bool,
    ) -> Result<(), CodeGenError> {
        let (prefix, before, after) = if is_mutable {
            ("mutable_", "", "")
        } else {
            ("", "const ", " const")
        };
        let def = self.enum_of(&field.ty)?;
        if !def.uses_multiple_type_instances {
            self.code.add(format!(
                "  template<typename T> {before}T *{{{{NULLABLE_EXT}}}}{prefix}{{{{FIELD_NAME}}}}_as(){after};"
            ));
        }
        for val in def.vals.iter().filter(|val| !is_none(val)) {
            let ty = format!("{before}{} *", self.union_element(val, false)?);
            let value = wrap_name(&def.def.namespace, &self.enum_val_use(def, val));
            let name = self.field_name(field);
            let member = escape(&val.name);
            let type_getter = self.union_type_name(field);
            let nullable = self.nullable();
            self.code.add(format!(
                "  {ty}{nullable}{prefix}{name}_as_{member}(){after} {{
    return {type_getter}() == {value} ? static_cast<{ty}>({prefix}{name}()) : nullptr;
  }}"
            ));
        }
        Ok(())
    }

    /// `x_as<T>()` for the members of all union fields.
    fn gen_union_specializations(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let unions = def
            .fields
            .iter()
            .filter(|field| !field.deprecated && field.ty.base_type == BaseType::Union);
        for field in unions {
            let union_def = self.enum_of(&field.ty)?;
            if union_def.uses_multiple_type_instances {
                continue;
            }
            let name = self.field_name(field);
            for val in union_def.vals.iter().filter(|val| !is_none(val)) {
                let element = self.union_element(val, false)?;
                let member = escape(&val.name);
                self.code.add(format!(
                    "template<> inline const {element} *{{{{STRUCT_NAME}}}}::{name}_as<{element}>() const {{
  return {name}_as_{member}();
}}
"
                ));
                if self.opts.mutable_buffer {
                    self.code.add(format!(
                        "template<> inline {element} *{{{{STRUCT_NAME}}}}::mutable_{name}_as<{element}>() {{
  return mutable_{name}_as_{member}();
}}
"
                    ));
                }
            }
        }
        Ok(())
    }

    fn gen_table_field_setter(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.field_name(field);
        let offset = self.offset_name(field);
        if !ty.base_type.is_scalar() {
            let after_pointer = format!(" *{}", self.nullable());
            let mutable_type = self.type_get(ty, " ", "", &after_pointer, true)?;
            if ty.base_type == BaseType::Union {
                self.gen_union_as_getters(field, true)?;
            }
            let call = if ty.is_vector() && field.constant == "[]" {
                self.vector_or_empty(field, "GetMutableVectorPointer")?
            } else {
                let getter = self.pointer_getter(field);
                let call = format!("{getter}<{mutable_type}>({offset})");
                self.underlying_cast(field, true, &call)
            };
            self.code.add(format!(
                "  {mutable_type}mutable_{name}() {{
    return {call};
  }}"
            ));
            return Ok(());
        }
        // The type of a union cannot change without its value.
        if self.idl.is_union(ty) {
            return Ok(());
        }
        let wire = self.type_wire(ty, "", false, field.offset64)?;
        let face = self.type_basic(ty, true);
        let value = self.underlying_cast(field, false, &format!("_{name}"));
        let (parameter_default, default) = if field.is_scalar_optional() {
            (String::new(), String::new())
        } else {
            let default = self.default_constant(field)?;
            let parameter = if ty.base_type.is_bool() {
                default.clone()
            } else {
                self.underlying_cast(field, true, &default)
            };
            (format!(" = {parameter}"), format!(", {default}"))
        };
        self.code.add(format!(
            "  bool mutate_{name}({face} _{name}{parameter_default}) {{
    return SetField<{wire}>({offset}, {value}{default});
  }}"
        ));
        Ok(())
    }

    /// The checks of one field in `Verify()`.
    fn gen_verify_call(&mut self, field: &FieldDef) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.field_name(field);
        let offset = self.offset_name(field);
        let required = if field.is_required() { "Required" } else { "" };
        let width = if field.offset64 { "64" } else { "" };
        let mut calls = Vec::new();
        if ty.base_type.is_scalar() || self.idl.is_struct(ty) {
            let size = self.type_size(ty)?;
            let align = self.idl.inline_alignment(ty);
            calls.push(format!(
                "VerifyField{required}<{size}>(verifier, {offset}, {align})"
            ));
        } else {
            calls.push(format!("VerifyOffset{width}{required}(verifier, {offset})"));
        }
        match ty.base_type {
            BaseType::Union => {
                let union_name = self.enum_of(ty)?.name();
                calls.push(format!(
                    "Verify{union_name}(verifier, {name}(), {name}_type())"
                ));
            }
            BaseType::Struct if self.idl.is_table(ty) => {
                calls.push(format!("verifier.VerifyTable({name}())"));
            }
            BaseType::String if field.constant != "0" => {
                let size = if field.offset64 {
                    "<::flatbuffers::uoffset64_t>"
                } else {
                    ""
                };
                calls.push(format!("VerifyStringWithDefault{size}(verifier, {offset})"));
            }
            BaseType::String => calls.push(format!("verifier.VerifyString({name}())")),
            BaseType::Vector | BaseType::Vector64 => {
                if field.constant == "[]" {
                    let element = self.element_wire(field)?;
                    let size = size_argument(field);
                    calls.push(format!(
                        "VerifyVector{width}WithDefault<{element}{size}>(verifier, {offset})"
                    ));
                } else {
                    calls.push(format!("verifier.VerifyVector({name}())"));
                }
                match ty.element {
                    BaseType::String => {
                        calls.push(format!("verifier.VerifyVectorOfStrings({name}())"));
                    }
                    BaseType::Struct if self.idl.is_vector_of_table(ty) => {
                        calls.push(format!("verifier.VerifyVectorOfTables({name}())"));
                    }
                    BaseType::Union => {
                        let union_name = self.enum_of(ty)?.name();
                        calls.push(format!(
                            "Verify{union_name}Vector(verifier, {name}(), {name}_type())"
                        ));
                    }
                    _ => {}
                }
                if let Some(nested) = self.nested_flatbuffer_name(field) {
                    calls.push(format!(
                        "verifier.template VerifyNestedFlatBuffer<{nested}>({name}(), nullptr)"
                    ));
                } else if field.flexbuffer {
                    calls.push(format!(
                        "flexbuffers::VerifyNestedFlexBuffer({name}(), verifier)"
                    ));
                }
            }
            _ => {}
        }
        for call in calls {
            self.code.add(format!(" &&\n           {call}\\"));
        }
        Ok(())
    }
}

/// The template argument for the size type of a `vector64` field.
fn size_argument(field: &FieldDef) -> &'static str {
    if field.ty.base_type == BaseType::Vector64 {
        ", ::flatbuffers::uoffset64_t"
    } else {
        ""
    }
}
