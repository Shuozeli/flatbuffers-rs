//! Type tables of the mini reflection and the traits of C++17.

use super::super::model::{BaseType, EnumDef, StructDef, Type};
use super::super::options::MiniReflect;
use super::types::{escape, number};
use super::{wrap, Generator};
use crate::codegen::CodeGenError;

/// What a type table says about a declaration.
struct TypeTable<'b> {
    name: &'b str,
    sequence: &'static str,
    /// Name and type of the fields or members.
    entries: Vec<(String, Type)>,
    /// Enum values or struct offsets.
    values: String,
}

fn elementary_type(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::UType => "ET_UTYPE",
        BaseType::Bool => "ET_BOOL",
        BaseType::Char => "ET_CHAR",
        BaseType::UChar => "ET_UCHAR",
        BaseType::Short => "ET_SHORT",
        BaseType::UShort => "ET_USHORT",
        BaseType::Int => "ET_INT",
        BaseType::UInt => "ET_UINT",
        BaseType::Long => "ET_LONG",
        BaseType::ULong => "ET_ULONG",
        BaseType::Float => "ET_FLOAT",
        BaseType::Double => "ET_DOUBLE",
        BaseType::String => "ET_STRING",
        BaseType::None
        | BaseType::Vector
        | BaseType::Struct
        | BaseType::Union
        | BaseType::Array
        | BaseType::Vector64 => "ET_SEQUENCE",
    }
}

impl Generator<'_> {
    pub(super) fn gen_mini_reflect_pre(&mut self, def: &StructDef) {
        self.code.set("NAME", def.name());
        self.code
            .add("inline const ::flatbuffers::TypeTable *{{NAME}}TypeTable();\n");
    }

    pub(super) fn gen_mini_reflect_struct(&mut self, def: &StructDef) -> Result<(), CodeGenError> {
        let values = if def.fixed {
            def.fields
                .iter()
                .map(|field| format!("{}, ", field.offset))
                .collect::<String>()
                + &def.bytesize.to_string()
        } else {
            String::new()
        };
        let entries = def.fields.iter();
        self.gen_mini_reflect(TypeTable {
            name: def.name(),
            sequence: if def.fixed { "ST_STRUCT" } else { "ST_TABLE" },
            entries: entries
                .map(|field| (self.field_name(field), field.ty))
                .collect(),
            values,
        });
        Ok(())
    }

    pub(super) fn gen_mini_reflect_enum(&mut self, def: &EnumDef) -> Result<(), CodeGenError> {
        let is_consecutive_from_zero = def.min_value().is_some_and(|val| val.is_zero())
            && def.vals.len() as u64 - 1 == def.full_distance();
        let values = if is_consecutive_from_zero {
            String::new()
        } else {
            let base_type = def.underlying_type.base_type;
            def.vals
                .iter()
                .map(|val| number(&def.value_text(val), base_type))
                .collect::<Vec<_>>()
                .join(", ")
        };
        self.gen_mini_reflect(TypeTable {
            name: def.name(),
            sequence: if def.is_union { "ST_UNION" } else { "ST_ENUM" },
            entries: def
                .vals
                .iter()
                .map(|val| {
                    let ty = if def.is_union {
                        val.union_type
                    } else {
                        def.underlying_type
                    };
                    (escape(&val.name), ty)
                })
                .collect(),
            values,
        });
        Ok(())
    }

    fn gen_mini_reflect(&mut self, table: TypeTable<'_>) {
        let mut type_codes = Vec::new();
        let mut refs: Vec<String> = Vec::new();
        let mut array_sizes = String::new();
        for (_, ty) in &table.entries {
            let is_series = ty.is_series();
            let single = if is_series { ty.element } else { ty.base_type };
            let target = self
                .idl
                .type_struct(ty)
                .map(|def| &def.def)
                .or_else(|| self.idl.type_enum(ty).map(|def| &def.def))
                .map(wrap);
            let index = match target {
                None => "-1".to_string(),
                Some(target) => {
                    let known = refs.iter().position(|other| *other == target);
                    known
                        .unwrap_or_else(|| {
                            refs.push(target);
                            refs.len() - 1
                        })
                        .to_string()
                }
            };
            if ty.is_array() {
                array_sizes.push_str(&format!("{}, ", ty.fixed_length));
            }
            type_codes.push(format!(
                "{{ ::flatbuffers::{}, {}, {index} }}",
                elementary_type(single),
                u8::from(is_series)
            ));
        }
        let count = table.entries.len();
        let has_names = count > 0 && self.opts.mini_reflect == MiniReflect::TypesAndNames;

        self.code.set("NAME", table.name);
        self.code
            .add("inline const ::flatbuffers::TypeTable *{{NAME}}TypeTable() {");
        const SEPARATOR: &str = ",\n    ";
        if count > 0 {
            self.code.add(format!(
                "  static const ::flatbuffers::TypeCode type_codes[] = {{\n    {}\n  }};",
                type_codes.join(SEPARATOR)
            ));
        }
        if !refs.is_empty() {
            let functions: Vec<_> = refs.iter().map(|name| format!("{name}TypeTable")).collect();
            self.code.add(format!(
                "  static const ::flatbuffers::TypeFunction type_refs[] = {{\n    {}\n  }};",
                functions.join(SEPARATOR)
            ));
        }
        if !array_sizes.is_empty() {
            self.code.add(format!(
                "  static const int16_t array_sizes[] = {{ {array_sizes} }};"
            ));
        }
        if !table.values.is_empty() {
            self.code.add(format!(
                "  static const int64_t values[] = {{ {} }};",
                table.values
            ));
        }
        if has_names {
            let names: Vec<_> = table
                .entries
                .iter()
                .map(|(name, _)| format!("\"{name}\""))
                .collect();
            self.code.add(format!(
                "  static const char * const names[] = {{\n    {}\n  }};",
                names.join(SEPARATOR)
            ));
        }
        let or_null = |is_set: bool, name: &'static str| if is_set { name } else { "nullptr" };
        self.code.add(format!(
            "  static const ::flatbuffers::TypeTable tt = {{
    ::flatbuffers::{}, {count}, {}, {}, {}, {}, {}
  }};
  return &tt;
}}
",
            table.sequence,
            or_null(count > 0, "type_codes"),
            or_null(!refs.is_empty(), "type_refs"),
            or_null(!array_sizes.is_empty(), "array_sizes"),
            or_null(!table.values.is_empty(), "values"),
            or_null(has_names, "names"),
        ));
    }

    /// `get_field<Index>()` of `--cpp-static-reflection`.
    pub(super) fn gen_index_getter(&mut self, def: &StructDef) {
        if def.fields.is_empty() {
            return;
        }
        self.code
            .add("  template<size_t Index>\n  auto get_field() const {");
        let fields = def.fields.iter().filter(|field| !field.deprecated);
        for (index, field) in fields.enumerate() {
            let head = if index == 0 { "         " } else { "    else " };
            let name = self.field_name(field);
            self.code.set("FIELD_NAME", &name);
            self.code.add(format!(
                "{head}if constexpr (Index == {index}) return {name}();"
            ));
        }
        self.code
            .add("    else static_assert(Index != -1, \"Invalid Field Index\");\n  }");
    }

    /// The `Traits` of a table or struct, for C++17.
    pub(super) fn gen_traits(&mut self, def: &StructDef) {
        self.code
            .add("struct {{STRUCT_NAME}}::Traits {\n  using type = {{STRUCT_NAME}};");
        if !def.fixed {
            self.code
                .add("  static auto constexpr Create = Create{{STRUCT_NAME}};");
        }
        if self.opts.cpp_static_reflection {
            let mut name = def.def.namespace.join(".");
            if !name.is_empty() {
                name.push('.');
            }
            name.push_str(&escape(def.name()));
            self.code.set("FULLY_QUALIFIED_NAME", name);
            self.code.add(
                "  static constexpr auto name = \"{{STRUCT_NAME}}\";
  static constexpr auto fully_qualified_name = \"{{FULLY_QUALIFIED_NAME}}\";",
            );
            let count = def.fields.iter().filter(|field| !field.deprecated).count();
            self.code.add(format!(
                "  static constexpr size_t fields_number = {count};"
            ));
            self.gen_field_names(def);
            if !def.fields.is_empty() {
                self.code.add(
                    "  template<size_t Index>
  using FieldType = decltype(std::declval<type>().get_field<Index>());",
                );
            }
        }
        self.code.add("};\n");
    }

    fn gen_field_names(&mut self, def: &StructDef) {
        self.code
            .add("  static constexpr std::array<const char *, fields_number> field_names = {\\");
        if def.fields.is_empty() {
            self.code.add("};");
            return;
        }
        self.code.add("");
        for (i, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            let name = self.field_name(field);
            self.code.set("FIELD_NAME", &name);
            self.code.add(format!("    \"{name}\"\\"));
            if i + 1 < def.fields.len() {
                self.code.add(",");
            }
        }
        self.code.add("\n  };");
    }
}
