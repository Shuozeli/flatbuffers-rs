//! Conversion between tables and their object API types.

use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::types::{escape, is_pointer_vector, strip_union_type};
use super::{wrap, wrap_name, CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

impl Generator<'_> {
    pub(super) fn table_create_signature(&self, def: &StructDef, declaration: bool) -> String {
        let name = escape(def.name());
        format!(
            "::flatbuffers::Offset<{name}> Create{name}({} &_fbb, const {} *_o, const ::flatbuffers::rehasher_function_t *_rehasher{})",
            self.builder(),
            self.native_name(def),
            default_argument(declaration)
        )
    }

    pub(super) fn table_pack_signature(&self, def: &StructDef, in_class: bool) -> String {
        let name = escape(def.name());
        let kind = if in_class { "static " } else { "" };
        format!(
            "{kind}::flatbuffers::Offset<{name}> {}Pack({} &_fbb, const {}* _o, const ::flatbuffers::rehasher_function_t *_rehasher{})",
            class_prefix(def, in_class),
            self.builder(),
            self.native_name(def),
            default_argument(in_class)
        )
    }

    pub(super) fn table_unpack_signature(&self, def: &StructDef, in_class: bool) -> String {
        format!(
            "{} *{}UnPack(const ::flatbuffers::resolver_function_t *_resolver{}) const",
            self.native_name(def),
            class_prefix(def, in_class),
            default_argument(in_class)
        )
    }

    pub(super) fn table_unpack_to_signature(&self, def: &StructDef, in_class: bool) -> String {
        format!(
            "void {}UnPackTo({} *_o, const ::flatbuffers::resolver_function_t *_resolver{}) const",
            class_prefix(def, in_class),
            self.native_name(def),
            default_argument(in_class)
        )
    }

    /// Functions of a table that need the complete types of its fields.
    pub(super) fn gen_table_post(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        if !self.opts.generate_object_based_api {
            return Ok(());
        }
        let has_native_type = def.def.attributes.has("native_type");
        self.code.set("STRUCT_NAME", escape(def.name()));
        self.code.set("NATIVE_NAME", self.native_name(def));
        if !has_native_type {
            if self.opts.gen_compare {
                self.gen_compare_operator(def, "")?;
                self.code.add("");
            }
            self.gen_copy_definitions(def)?;
        }

        self.code.add(format!(
            "inline {} {{",
            self.table_unpack_signature(def, false)
        ));
        match self.std {
            CppStandard::X0 => {
                let name = self.wrapped_native_name(def);
                let pointer = self.native_ptr(&name, None, false);
                self.code.add(format!(
                    "  {pointer} _o = {pointer}(new {{{{NATIVE_NAME}}}}());"
                ));
            }
            CppStandard::Cpp11 => self
                .code
                .add("  auto _o = std::unique_ptr<{{NATIVE_NAME}}>(new {{NATIVE_NAME}}());"),
            CppStandard::Cpp17 => self
                .code
                .add("  auto _o = std::make_unique<{{NATIVE_NAME}}>();"),
        }
        self.code
            .add("  UnPackTo(_o.get(), _resolver);\n  return _o.release();\n}\n");
        if !has_native_type {
            self.gen_unpack_to(def)?;
        }
        self.code.add(format!(
            "inline {} {{
  return {{{{STRUCT_NAME}}}}::Pack(_fbb, _o, _rehasher);
}}
",
            self.table_create_signature(def, false)
        ));
        if !has_native_type {
            self.gen_pack(def)?;
        }
        Ok(())
    }

    fn gen_unpack_to(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        self.code.add(format!(
            "inline {} {{\n  (void)_o;\n  (void)_resolver;",
            self.table_unpack_to_signature(def, false)
        ));
        for (i, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            let name = self.field_name(field);
            let statement = self.unpack_statement(field, def.fields.get(i + 1))?;
            let check = if field.is_scalar() { "" } else { "if (_e) " };
            self.code
                .add(format!("  {{ auto _e = {name}(); {check}{statement} }}"));
        }
        self.code.add("}\n");
        Ok(())
    }

    /// Assign the value `_e` of a field to the member of `_o`. `next` is the
    /// union field if `field` is its discriminator.
    fn unpack_statement(&self, field: &FieldDef, next: Option<&FieldDef>) -> Text {
        let name = self.field_name(field);
        match field.ty.base_type {
            BaseType::Vector | BaseType::Vector64 => self.unpack_vector(field),
            BaseType::UType => {
                let union_field = next
                    .filter(|next| next.ty.base_type == BaseType::Union)
                    .ok_or_else(|| {
                        CodeGenError::Internal(format!(
                            "no union follows its discriminator '{}'",
                            field.name()
                        ))
                    })?;
                Ok(format!("_o->{}.type = _e;", self.field_name(union_field)))
            }
            BaseType::Union => Ok(format!(
                "_o->{name}.value = {};",
                self.unpack_union(field, "", "")?
            )),
            _ if field.def.attributes.has("cpp_type") => {
                let pointer = self.ptr_type(Some(field));
                let otherwise = if pointer == "naked" {
                    format!(" else _o->{name} = nullptr;")
                } else {
                    "/* else do nothing */;".to_string()
                };
                Ok(format!("/*scalar resolver, {pointer}*/ if (_resolver) (*_resolver)(reinterpret_cast<void **>(&_o->{name}), static_cast<::flatbuffers::hash_value_t>(_e));{otherwise}"))
            }
            _ => {
                let value = self.unpack_value(&field.ty, "_e", false, field)?;
                let assignment = format!("_o->{name} = {value};");
                if self.idl.is_table(&field.ty) {
                    let get = self.ptr_get(field);
                    Ok(format!("{{ if(_o->{name}) {{ _e->UnPackTo(_o->{name}{get}, _resolver); }} else {{ {assignment} }} }} else if (_o->{name}) {{ _o->{name}.reset(); }}"))
                } else {
                    Ok(assignment)
                }
            }
        }
    }

    fn unpack_vector(&self, field: &FieldDef) -> Text {
        let ty = &field.ty;
        let name = self.field_name(field);
        let name = if ty.element == BaseType::UType {
            strip_union_type(&name)
        } else {
            &name
        };
        let resize = format!("{{ _o->{name}.resize(_e->size()); ");
        if ty.enum_def.is_none() && !ty.element.is_bool() && ty.element.is_one_byte() {
            // Fast, but wrong for enums, `vector<bool>` and larger integers.
            return Ok(format!(
                "{resize}std::copy(_e->begin(), _e->end(), _o->{name}.begin()); }}"
            ));
        }
        let mut value = "_e->Get(_i)".to_string();
        if let Some(def) = self.idl.type_enum(ty) {
            value = format!("static_cast<{}>({value})", wrap(&def.def));
        }
        if ty.element.is_bool() {
            value.push_str(" != 0");
        }
        let access = match ty.element {
            BaseType::UType => ".type",
            BaseType::Union => ".value",
            _ => "",
        };
        let index = if ty.base_type == BaseType::Vector64 {
            "::flatbuffers::uoffset64_t"
        } else {
            "::flatbuffers::uoffset_t"
        };
        let target = format!("_o->{name}[_i]");
        let body = if field.def.attributes.has("cpp_type") {
            let pointer = self.ptr_type(Some(field));
            let otherwise = if pointer == "naked" {
                format!(" else {target}{access} = nullptr; ")
            } else {
                "/* else do nothing */".to_string()
            };
            format!("/*vector resolver, {pointer}*/ if (_resolver) (*_resolver)(reinterpret_cast<void **>(&{target}{access}), static_cast<::flatbuffers::hash_value_t>({value}));{otherwise}")
        } else {
            let unpacked = self.unpack_value(&ty.vector_type(), &value, true, field)?;
            let assignment = format!("{target}{access} = {unpacked}; ");
            if is_pointer_vector(self, field) {
                let get = self.ptr_get(field);
                format!("if({target}) {{ {value}->UnPackTo({target}{get}, _resolver); }} else {{ {assignment}}} ")
            } else {
                assignment
            }
        };
        Ok(format!("{resize}for ({index} _i = 0; _i < _e->size(); _i++) {{ {body}}} }} else {{ _o->{name}.resize(0); }}"))
    }

    fn unpack_union(&self, field: &FieldDef, value_access: &str, type_access: &str) -> Text {
        Ok(format!(
            "{}Union::UnPack(_e{value_access}, {}(){type_access}, _resolver)",
            wrap(&self.enum_of(&field.ty)?.def),
            self.union_type_name(field)
        ))
    }

    /// The object API value for `value` of type `ty`.
    fn unpack_value(&self, ty: &Type, value: &str, in_vector: bool, field: &FieldDef) -> Text {
        let is_inline = in_vector || field.native_inline;
        Ok(match ty.base_type {
            BaseType::String if self.flexible_string_constructor(field) => format!(
                "{}({value}->c_str(), {value}->size())",
                self.native_string(field)
            ),
            BaseType::String => format!("{value}->str()"),
            BaseType::Struct => {
                let def = self.struct_of(ty)?;
                let attributes = &def.def.attributes;
                if !def.fixed {
                    let name = self.wrapped_native_name(def);
                    let pointer = self.native_ptr(&name, Some(field), true);
                    let dereference = if field.native_inline { "*" } else { "" };
                    format!("{dereference}{pointer}({value}->UnPack(_resolver))")
                } else if let Some(native_type) = attributes.lookup("native_type") {
                    let suffix = attributes.lookup("native_type_pack_name").unwrap_or("");
                    let call = format!("::flatbuffers::UnPack{suffix}(*{value})");
                    if is_inline {
                        call
                    } else {
                        let pointer = self.native_ptr(native_type, Some(field), true);
                        format!("{pointer}(new {native_type}({call}))")
                    }
                } else if is_inline {
                    format!("*{value}")
                } else {
                    let name = wrap(&def.def);
                    let pointer = self.native_ptr(&name, Some(field), true);
                    format!("{pointer}(new {name}(*{value}))")
                }
            }
            BaseType::Union if in_vector => {
                let type_access = format!("->GetEnum<{}>(_i)", self.enum_of(ty)?.name());
                self.unpack_union(field, "->Get(_i)", &type_access)?
            }
            BaseType::Union => self.unpack_union(field, "", "")?,
            _ => value.to_string(),
        })
    }

    fn gen_pack(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let signature = self.table_pack_signature(def, false);
        let (builder, native_name) = (self.builder(), self.native_name(def));
        self.code.add(format!(
            "inline {signature} {{
  (void)_rehasher;
  (void)_o;
  struct _VectorArgs {{ {builder} *__fbb; const {native_name}* __o; const ::flatbuffers::rehasher_function_t *__rehasher; }} _va = {{ &_fbb, _o, _rehasher}}; (void)_va;"
        ));
        let fields = || def.fields.iter().filter(|field| !field.deprecated);
        for field in fields() {
            let name = self.field_name(field);
            if field.ty.is_vector() {
                let size = format!("_o->{name}.size()");
                if let Some(align) = self.vector_force_align(field, &size)? {
                    self.code.add(format!("  {align}"));
                }
            }
            let value = self.pack_value(field)?;
            self.code.add(format!("  auto _{name} = {value};"));
        }
        self.gen_create_call(def);
        for field in fields() {
            let name = self.field_name(field);
            // Structs with a native type are converted to a local variable.
            let has_native_type = self.idl.is_struct(&field.ty)
                && self.struct_of(&field.ty)?.def.attributes.has("native_type");
            self.code.add(if !has_native_type {
                format!(",\n      _{name}\\")
            } else if field.native_inline {
                format!(",\n      &_{name}\\")
            } else {
                format!(",\n      _o->{name} ? &_{name} : nullptr\\")
            });
        }
        self.code.add(");\n}\n");
        Ok(())
    }

    /// The argument of the create function for a member of `_o`.
    fn pack_value(&self, field: &FieldDef) -> Text {
        let ty = &field.ty;
        let name = self.field_name(field);
        let is_types = ty.is_vector() && ty.element == BaseType::UType;
        let mut value = if ty.base_type == BaseType::UType {
            format!("_o->{}.type", strip_union_type(&name))
        } else if is_types {
            format!("_o->{}", strip_union_type(&name))
        } else {
            format!("_o->{name}")
        };
        if !ty.is_vector() && field.def.attributes.has("cpp_type") {
            value = format!(
                "_rehasher ? static_cast<{}>((*_rehasher)({value}{})) : 0",
                self.type_basic(ty, false),
                self.ptr_get(field)
            );
        }
        Ok(match ty.base_type {
            BaseType::String => {
                let function = match (field.shared, field.offset64) {
                    (true, _) => "CreateSharedString",
                    (false, true) => "CreateString<::flatbuffers::Offset64>",
                    (false, false) => "CreateString",
                };
                let call = format!("_fbb.{function}({value})");
                if field.is_required() {
                    call
                } else {
                    let empty = if self.opts.set_empty_strings_to_null {
                        "0"
                    } else {
                        "_fbb.CreateSharedString(\"\")"
                    };
                    format!("{value}.empty() ? {empty} : {call}")
                }
            }
            BaseType::Vector | BaseType::Vector64 => {
                let call = self.pack_vector(field, &value)?;
                if field.def.attributes.has("nested_flatbuffer")
                    || (self.opts.set_empty_vectors_to_null && !field.is_required())
                {
                    format!("{value}.size() ? {call} : 0")
                } else {
                    call
                }
            }
            BaseType::Union => format!("{value}.Pack(_fbb)"),
            BaseType::Struct => self.pack_struct(field, &name, &value)?,
            _ => value,
        })
    }

    fn pack_struct(&self, field: &FieldDef, name: &str, value: &str) -> Text {
        let def = self.struct_of(&field.ty)?;
        let attributes = &def.def.attributes;
        let get = self.ptr_get(field);
        Ok(if !def.fixed {
            let get = if field.native_inline { "" } else { get };
            format!(
                "{value} ? {}(_fbb, {value}{get}, _rehasher) : 0",
                create_function(def)
            )
        } else if attributes.has("native_type") {
            if field.native_inline {
                let suffix = attributes.lookup("native_type_pack_name").unwrap_or("");
                format!("::flatbuffers::Pack{suffix}({value})")
            } else {
                // A second statement fills the variable.
                format!(
                    "{}{{}}; if (_o->{name}) _{name} = ::flatbuffers::Pack(*_o->{name})",
                    wrap(&def.def)
                )
            }
        } else if field.native_inline {
            format!("&{value}")
        } else {
            format!("{value} ? {value}{get} : nullptr")
        })
    }

    fn pack_vector(&self, field: &FieldDef, value: &str) -> Text {
        let ty = &field.ty;
        let element = ty.vector_type();
        // For a vector with 32-bit sizes behind a 64-bit offset.
        let wide = if ty.base_type == BaseType::Vector64 {
            "64"
        } else if field.offset64 {
            "64<::flatbuffers::Vector>"
        } else {
            ""
        };
        Ok(match element.base_type {
            BaseType::String if self.native_string(field) == "std::string" => {
                format!("_fbb.CreateVectorOfStrings({value})")
            }
            BaseType::String => format!("_fbb.CreateVector<::flatbuffers::Offset<::flatbuffers::String>> ({value}.size(), [](size_t i, _VectorArgs *__va) {{ return __va->__fbb->CreateString(__va->_{value}[i]); }}, &_va )"),
            BaseType::Struct => {
                let def = self.struct_of(&element)?;
                let attributes = &def.def.attributes;
                let name = wrap(&def.def);
                if !def.fixed {
                    let item = if field.native_inline {
                        format!("&(__va->_{value}[i])")
                    } else {
                        format!("__va->_{value}[i]{}", self.ptr_get(field))
                    };
                    format!("_fbb.CreateVector<::flatbuffers::Offset<{name}>> ({value}.size(), [](size_t i, _VectorArgs *__va) {{ return {}(*__va->__fbb, {item}, __va->__rehasher); }}, &_va )", create_function(def))
                } else if let Some(native_type) = attributes.lookup("native_type") {
                    let pack = attributes
                        .lookup("native_type_pack_name")
                        .map(|suffix| format!(", ::flatbuffers::Pack{suffix}"))
                        .unwrap_or_default();
                    format!("_fbb.CreateVectorOfNativeStructs<{name}, {native_type}>({value}{pack})")
                } else {
                    format!("_fbb.CreateVectorOfStructs{wide}({value})")
                }
            }
            BaseType::Bool => format!("_fbb.CreateVector({value})"),
            BaseType::Union => format!("_fbb.CreateVector<::flatbuffers::Offset<void>>({value}.size(), [](size_t i, _VectorArgs *__va) {{ return __va->_{value}[i].Pack(*__va->__fbb, __va->__rehasher); }}, &_va)"),
            BaseType::UType => {
                let underlying = self.type_basic(&element, false);
                let (name, item) = if self.scoped_enums {
                    let name = escape(self.enum_of(ty)?.name());
                    (name, format!("__va->_{value}[i].type"))
                } else {
                    let item = format!("static_cast<{underlying}>(__va->_{value}[i].type)");
                    (underlying, item)
                };
                format!("_fbb.CreateVector<{name}>({value}.size(), [](size_t i, _VectorArgs *__va) {{ return {item}; }}, &_va)")
            }
            _ => match self.idl.type_enum(ty) {
                Some(def) if !self.element_user_facing(&element) => {
                    let base_type = self.type_basic(&def.underlying_type, false);
                    format!("_fbb.CreateVectorScalarCast<{base_type}>(::flatbuffers::data({value}), {value}.size())")
                }
                _ if field.def.attributes.has("cpp_type") => {
                    let name = self.type_basic(&element, false);
                    let get = self.ptr_get(field);
                    format!("_fbb.CreateVector<{name}>({value}.size(), [](size_t i, _VectorArgs *__va) {{ return __va->__rehasher ? static_cast<{name}>((*__va->__rehasher)(__va->_{value}[i]{get})) : 0; }}, &_va )")
                }
                _ => format!("_fbb.CreateVector{wide}({value})"),
            },
        })
    }
}

fn create_function(def: &StructDef) -> String {
    wrap_name(&def.def.namespace, &format!("Create{}", def.name()))
}

fn class_prefix(def: &StructDef, in_class: bool) -> String {
    if in_class {
        String::new()
    } else {
        escape(def.name()) + "::"
    }
}

fn default_argument(is_declaration: bool) -> &'static str {
    if is_declaration {
        " = nullptr"
    } else {
        ""
    }
}
