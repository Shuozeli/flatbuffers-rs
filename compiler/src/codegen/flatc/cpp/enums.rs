//! Enums and unions.

use super::super::model::{BaseType, EnumDef, EnumVal};
use super::types::{escape, number};
use super::{CppStandard, Generator, Text};
use crate::codegen::CodeGenError;

const VERIFY_DECLARATION: &str = "template <bool B = false>";
/// The definition must not repeat the default argument.
const VERIFY_DEFINITION: &str = "template <bool B>";

impl Generator<'_> {
    pub(super) fn gen_enum(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        let base_type = def.underlying_type.base_type;
        let name = escape(def.name());
        self.code.set("ENUM_NAME", &name);
        self.code
            .set("BASE_TYPE", self.type_basic(&def.underlying_type, false));
        self.gen_comment(&def.def.doc_comment, "");
        let kind = if self.scoped_enums {
            "enum class"
        } else {
            "enum"
        };
        self.code.add(format!("{kind} {name}\\"));
        if self.only_fixed_enums {
            self.code.add(" : {{BASE_TYPE}}\\");
        }
        self.code.add(" {");

        self.code.set("SEP", ",");
        for (i, val) in def.vals.iter().enumerate() {
            if i > 0 {
                self.code.add("{{SEP}}");
            }
            self.gen_comment(&val.doc_comment, "  ");
            self.code
                .set("KEY", self.enum_val_decl(def, &escape(&val.name)));
            self.code
                .set("VALUE", number(&def.value_text(val), base_type));
            self.code.add("  {{KEY}} = {{VALUE}}\\");
        }
        if self.opts.cpp_minify_enums {
            self.code.add("\n};");
            return Ok(());
        }

        let is_flags = def.def.attributes.has("bit_flags");
        if self.scoped_enums || self.prefixed_enums {
            let (min, max) = range(def)?;
            self.code.set("SEP", ",\n");
            // The smallest and largest value say nothing about flags.
            let extra = if is_flags {
                let all = number(&def.all_flags(), base_type);
                vec![("NONE", "0".to_string()), ("ANY", all)]
            } else if self.opts.emit_min_max_enum_values {
                let min = self.enum_val_decl(def, &escape(&min.name));
                let max = self.enum_val_decl(def, &escape(&max.name));
                vec![("MIN", min), ("MAX", max)]
            } else {
                Vec::new()
            };
            for (key, value) in extra {
                self.code.set("KEY", self.enum_val_decl(def, key));
                self.code.set("VALUE", value);
                self.code.add("{{SEP}}  {{KEY}} = {{VALUE}}\\");
            }
        }
        self.code.add("\n};");
        if self.scoped_enums && is_flags {
            self.code
                .add("FLATBUFFERS_DEFINE_BITMASK_OPERATORS({{ENUM_NAME}}, {{BASE_TYPE}})");
        }
        self.code.add("");
        self.gen_enum_array(def);
        self.gen_enum_string_table(def)?;
        if def.is_union && !def.uses_multiple_type_instances {
            self.gen_union_traits(def, "Traits", false)?;
        }
        if self.opts.generate_object_based_api && def.is_union {
            self.gen_union_object(def)?;
        }
        if def.is_union {
            self.code.add(VERIFY_DECLARATION);
            self.code.add(self.verify_signature(def) + ";");
            self.code.add(VERIFY_DECLARATION);
            self.code.add(self.verify_vector_signature(def) + ";");
            self.code.add("");
        }
        Ok(())
    }

    /// Map the type of a union member to its enum value.
    fn gen_union_traits(
        &mut self,
        def: &EnumDef,
        suffix: &str,
        native: bool,
    ) -> Result<(), CodeGenError> {
        let head = format!("{}{suffix}", escape(def.name()));
        for (i, val) in def.vals.iter().enumerate() {
            if i == 0 {
                self.code
                    .add(format!("template<typename T> struct {head} {{"));
            } else {
                let element = self.union_element(val, native)?;
                self.code
                    .add(format!("template<> struct {head}<{element}> {{"));
            }
            let value = self.enum_val_use(def, val);
            self.code.add(format!(
                "  static const {} enum_value = {value};",
                escape(def.name())
            ));
            self.code.add("};\n");
        }
        Ok(())
    }

    /// The union type of the object API.
    fn gen_union_object(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.set("NAME", escape(def.name()));
        self.code.set("NONE", self.none_value(def)?);
        if !def.uses_multiple_type_instances {
            self.gen_union_traits(def, "UnionTraits", true)?;
        }
        self.code.add(
            "struct {{NAME}}Union {
  {{NAME}} type;
  void *value;

  {{NAME}}Union() : type({{NONE}}), value(nullptr) {}
  {{NAME}}Union({{NAME}}Union&& u) FLATBUFFERS_NOEXCEPT :
    type({{NONE}}), value(nullptr)
    { std::swap(type, u.type); std::swap(value, u.value); }
  {{NAME}}Union(const {{NAME}}Union &);
  {{NAME}}Union &operator=(const {{NAME}}Union &u)
    { {{NAME}}Union t(u); std::swap(type, t.type); std::swap(value, t.value); return *this; }
  {{NAME}}Union &operator=({{NAME}}Union &&u) FLATBUFFERS_NOEXCEPT
    { std::swap(type, u.type); std::swap(value, u.value); return *this; }
  ~{{NAME}}Union() { Reset(); }

  void Reset();
",
        );
        if !def.uses_multiple_type_instances {
            self.code.add(
                "  template <typename T>
  void Set(T&& val) {
    typedef typename std::remove_reference<T>::type RT;
    Reset();
    type = {{NAME}}UnionTraits<RT>::enum_value;
    if (type != {{NONE}}) {
      value = new RT(std::forward<T>(val));
    }
  }
",
            );
        }
        self.code
            .add(format!("  {};", self.unpack_signature(def, true)));
        self.code
            .add(format!("  {};\n", self.pack_signature(def, true)));
        for val in members(def) {
            self.code.set("NATIVE_TYPE", self.union_element(val, true)?);
            self.code.set("NATIVE_NAME", escape(&val.name));
            self.code.set("NATIVE_ID", self.enum_val_use(def, val));
            self.code.add(
                "  {{NATIVE_TYPE}} *As{{NATIVE_NAME}}() {
    return type == {{NATIVE_ID}} ?
      reinterpret_cast<{{NATIVE_TYPE}} *>(value) : nullptr;
  }
  const {{NATIVE_TYPE}} *As{{NATIVE_NAME}}() const {
    return type == {{NATIVE_ID}} ?
      reinterpret_cast<const {{NATIVE_TYPE}} *>(value) : nullptr;
  }",
            );
        }
        self.code.add("};\n");
        if self.opts.gen_compare {
            self.gen_union_compare(def)?;
        }
        Ok(())
    }

    fn gen_union_compare(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.add(
            "
inline bool operator==(const {{NAME}}Union &lhs, const {{NAME}}Union &rhs) {
  if (lhs.type != rhs.type) return false;
  switch (lhs.type) {",
        );
        for val in &def.vals {
            self.code.set("NATIVE_ID", self.enum_val_use(def, val));
            self.code.add("    case {{NATIVE_ID}}: {");
            if val.is_non_zero() {
                self.code.set("NATIVE_TYPE", self.union_element(val, true)?);
                self.code.add(
                    "      return *(reinterpret_cast<const {{NATIVE_TYPE}} *>(lhs.value)) ==
             *(reinterpret_cast<const {{NATIVE_TYPE}} *>(rhs.value));",
                );
            } else {
                self.code.add("      return true;");
            }
            self.code.add("    }");
        }
        self.code.add(
            "    default: {
      return false;
    }
  }
}

inline bool operator!=(const {{NAME}}Union &lhs, const {{NAME}}Union &rhs) {
    return !(lhs == rhs);
}
",
        );
        Ok(())
    }

    fn gen_enum_array(&mut self, def: &EnumDef) {
        self.code.add(format!(
            "inline const {{{{ENUM_NAME}}}} (&EnumValues{{{{ENUM_NAME}}}}())[{}] {{",
            def.vals.len()
        ));
        self.code.add("  static const {{ENUM_NAME}} values[] = {");
        for (i, val) in def.vals.iter().enumerate() {
            let comma = if i + 1 < def.vals.len() { "," } else { "" };
            let value = self.enum_val_use(def, val);
            self.code.add(format!("    {value}{comma}"));
        }
        self.code.add("  };\n  return values;\n}\n");
    }

    /// The names by value: a table, unless the values are too sparse.
    fn gen_enum_string_table(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        const MAX_SPARSENESS: u64 = 5;
        let (min, max) = range(def)?;
        let distance = def.full_distance();
        if distance / (def.vals.len() as u64) >= MAX_SPARSENESS {
            self.code
                .add("inline const char *EnumName{{ENUM_NAME}}({{ENUM_NAME}} e) {");
            self.code.add("  switch (e) {");
            for val in def.distinct_vals() {
                let label = self.enum_val_use(def, val);
                let name = escape(&val.name);
                self.code
                    .add(format!("    case {label}: return \"{name}\";"));
            }
            self.code.add("    default: return \"\";\n  }\n}\n");
            return Ok(());
        }
        self.code
            .add("inline const char * const *EnumNames{{ENUM_NAME}}() {");
        self.code.add(format!(
            "  static const char * const names[{}] = {{",
            distance + 2
        ));
        let mut previous = min;
        for val in def.distinct_vals() {
            for _ in 1..def.distance(previous, val) {
                self.code.add("    \"\",");
            }
            previous = val;
            self.code.add(format!("    \"{}\",", escape(&val.name)));
        }
        self.code.add("    nullptr\n  };\n  return names;\n}\n");
        let first = self.enum_val_use(def, min);
        let last = self.enum_val_use(def, max);
        self.code
            .add("inline const char *EnumName{{ENUM_NAME}}({{ENUM_NAME}} e) {");
        self.code.add(format!(
            "  if (::flatbuffers::IsOutRange(e, {first}, {last})) return \"\";"
        ));
        self.code
            .add("  const size_t index = static_cast<size_t>(e)\\");
        if min.is_non_zero() {
            self.code.add(format!(" - static_cast<size_t>({first})\\"));
        }
        self.code
            .add(";\n  return EnumNames{{ENUM_NAME}}()[index];\n}\n");
        Ok(())
    }

    /// Functions of a union that need its complete member types.
    pub(super) fn gen_union_post(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.set("ENUM_NAME", escape(def.name()));
        self.gen_union_verifiers(def)?;
        if self.opts.generate_object_based_api {
            self.gen_union_unpack(def)?;
            self.gen_union_pack(def)?;
            self.gen_union_copy(def)?;
            self.gen_union_reset(def)?;
        }
        Ok(())
    }

    fn gen_union_verifiers(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.add(VERIFY_DEFINITION);
        self.code
            .add(format!("inline {} {{", self.verify_signature(def)));
        self.code.add("  switch (type) {");
        for val in &def.vals {
            self.code.set("LABEL", self.enum_val_use(def, val));
            if val.is_zero() {
                self.code
                    .add("    case {{LABEL}}: {\n      return true;\n    }");
                continue;
            }
            self.code.set("TYPE", self.union_element(val, false)?);
            self.code.add("    case {{LABEL}}: {");
            let element = self.idl.type_struct(&val.union_type);
            if let Some(element) = element.filter(|element| element.fixed) {
                self.code.set("ALIGN", element.minalign.to_string());
                self.code.add("      return verifier.template VerifyField<{{TYPE}}>(static_cast<const uint8_t *>(obj), 0, {{ALIGN}});");
            } else if val.union_type.base_type != BaseType::None {
                // Nothing for `NONE`, which is 1 with `bit_flags`.
                let function = if element.is_some() { "Table" } else { "String" };
                self.code
                    .add("      auto ptr = reinterpret_cast<const {{TYPE}} *>(obj);");
                self.code
                    .add(format!("      return verifier.Verify{function}(ptr);"));
            }
            self.code.add("    }");
        }
        // Values of newer schemas are fine.
        self.code.add("    default: return true;\n  }\n}\n");

        let name = escape(def.name());
        self.code.add(VERIFY_DEFINITION);
        self.code
            .add(format!("inline {} {{", self.verify_vector_signature(def)));
        self.code.add(format!(
            "  if (!values || !types) return !values && !types;
  if (values->size() != types->size()) return false;
  for (::flatbuffers::uoffset_t i = 0; i < values->size(); ++i) {{
    if (!Verify{name}(
        verifier,  values->Get(i), types->GetEnum<{name}>(i))) {{
      return false;
    }}
  }}
  return true;
}}
"
        ));
        Ok(())
    }

    fn gen_union_unpack(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code
            .add(format!("inline {} {{", self.unpack_signature(def, false)));
        self.code.add("  (void)resolver;\n  switch (type) {");
        for val in members(def) {
            self.code.set("LABEL", self.enum_val_use(def, val));
            let element = self.union_element(val, false)?;
            self.code.set("TYPE", &element);
            self.code.add(
                "    case {{LABEL}}: {
      auto ptr = reinterpret_cast<const {{TYPE}} *>(obj);",
            );
            match self.idl.type_struct(&val.union_type) {
                Some(target) if target.fixed => {
                    self.code.add(format!("      return new {element}(*ptr);"));
                }
                Some(_) => self.code.add("      return ptr->UnPack(resolver);"),
                None if val.union_type.is_string() => self
                    .code
                    .add("      return new std::string(ptr->c_str(), ptr->size());"),
                // Nothing for `NONE`, which is 1 with `bit_flags`.
                None => {}
            }
            self.code.add("    }");
        }
        self.code.add("    default: return nullptr;\n  }\n}\n");
        Ok(())
    }

    fn gen_union_pack(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code
            .add(format!("inline {} {{", self.pack_signature(def, false)));
        self.code.add("  (void)_rehasher;\n  switch (type) {");
        for val in members(def) {
            self.code.set("LABEL", self.enum_val_use(def, val));
            self.code.set("TYPE", self.union_element(val, true)?);
            self.code.add(
                "    case {{LABEL}}: {
      auto ptr = reinterpret_cast<const {{TYPE}} *>(value);",
            );
            match self.idl.type_struct(&val.union_type) {
                Some(target) if target.fixed => {
                    self.code
                        .add("      return _fbb.CreateStruct(*ptr).Union();");
                }
                Some(target) => {
                    self.code.set("NAME", target.name());
                    self.code
                        .add("      return Create{{NAME}}(_fbb, ptr, _rehasher).Union();");
                }
                None if val.union_type.is_string() => self
                    .code
                    .add("      return _fbb.CreateString(*ptr).Union();"),
                None => {}
            }
            self.code.add("    }");
        }
        self.code.add("    default: return 0;\n  }\n}\n");
        Ok(())
    }

    fn gen_union_copy(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.add("inline {{ENUM_NAME}}Union::{{ENUM_NAME}}Union(const {{ENUM_NAME}}Union &u) : type(u.type), value(nullptr) {");
        self.code.add("  switch (type) {");
        for val in members(def) {
            self.code.set("LABEL", self.enum_val_use(def, val));
            self.code.set("TYPE", self.union_element(val, true)?);
            self.code.add("    case {{LABEL}}: {");
            // Before C++11, tables with owning pointers cannot be copied.
            let copyable = self.std >= CppStandard::Cpp11
                || !self
                    .idl
                    .type_struct(&val.union_type)
                    .filter(|target| !target.fixed)
                    .is_some_and(|target| {
                        target.fields.iter().any(|field| {
                            !field.deprecated
                                && field.ty.struct_def.is_some()
                                && !field.native_inline
                        })
                    });
            self.code.add(if copyable {
                "      value = new {{TYPE}}(*reinterpret_cast<{{TYPE}} *>(u.value));"
            } else {
                "      FLATBUFFERS_ASSERT(false);  // {{TYPE}} not copyable."
            });
            self.code.add("      break;\n    }");
        }
        self.code.add("    default:\n      break;\n  }\n}\n");
        Ok(())
    }

    fn gen_union_reset(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        self.code.set("NONE", self.none_value(def)?);
        self.code
            .add("inline void {{ENUM_NAME}}Union::Reset() {\n  switch (type) {");
        for val in members(def) {
            self.code.set("LABEL", self.enum_val_use(def, val));
            self.code.set("TYPE", self.union_element(val, true)?);
            self.code.add(
                "    case {{LABEL}}: {
      auto ptr = reinterpret_cast<{{TYPE}} *>(value);
      delete ptr;
      break;
    }",
            );
        }
        self.code.add(
            "    default: break;
  }
  value = nullptr;
  type = {{NONE}};
}
",
        );
        Ok(())
    }

    fn none_value(&self, def: &EnumDef) -> Text {
        let none = def
            .lookup("NONE")
            .ok_or_else(|| CodeGenError::Internal(format!("union '{}' has no NONE", def.name())))?;
        Ok(self.enum_val_use(def, none))
    }

    fn verify_signature(&self, def: &EnumDef) -> String {
        let name = escape(def.name());
        format!("bool Verify{name}(::flatbuffers::VerifierTemplate<B> &verifier, const void *obj, {name} type)")
    }

    fn verify_vector_signature(&self, def: &EnumDef) -> String {
        let name = escape(def.name());
        let element = if self.scoped_enums {
            name.clone()
        } else {
            self.type_basic(&def.underlying_type, false)
        };
        format!("bool Verify{name}Vector(::flatbuffers::VerifierTemplate<B> &verifier, const ::flatbuffers::Vector<::flatbuffers::Offset<void>> *values, const ::flatbuffers::Vector<{element}> *types)")
    }

    fn unpack_signature(&self, def: &EnumDef, in_class: bool) -> String {
        let name = escape(def.name());
        let head = if in_class {
            "static void *".to_string()
        } else {
            format!("void *{name}Union::")
        };
        format!("{head}UnPack(const void *obj, enum {name} type, const ::flatbuffers::resolver_function_t *resolver)")
    }

    fn pack_signature(&self, def: &EnumDef, in_class: bool) -> String {
        let (class, default) = if in_class {
            (String::new(), " = nullptr")
        } else {
            (format!("{}Union::", escape(def.name())), "")
        };
        let builder = self.builder();
        format!("::flatbuffers::Offset<void> {class}Pack({builder} &_fbb, const ::flatbuffers::rehasher_function_t *_rehasher{default}) const")
    }
}

/// The members of a union without `NONE`.
fn members(def: &EnumDef) -> impl Iterator<Item = &EnumVal> {
    def.vals.iter().filter(|val| val.is_non_zero())
}

fn range(def: &EnumDef) -> Result<(&EnumVal, &EnumVal), CodeGenError> {
    def.min_value()
        .zip(def.max_value())
        .ok_or_else(|| super::super::base::unsupported(&def.def, "an enum without values"))
}

/// Whether a type is a union member that is neither a table nor a struct.
pub(super) fn is_none(val: &EnumVal) -> bool {
    val.union_type.base_type == BaseType::None
}
