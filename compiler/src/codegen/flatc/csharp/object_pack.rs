//! `UnPack` and `Pack`: conversion between buffers and object API classes.

use super::object_api::union_value_member;
use super::{is_none, live_fields, member_name, property_name, Generator};
use crate::codegen::flatc::model::{BaseType, EnumDef, FieldDef, StructDef};
use crate::codegen::flatc::text::{convert_snake, Case};
use crate::codegen::CodeGenError;

/// A field on the way from a struct to a nested field, with the length of its
/// array, or 0.
type PathPart<'a> = (&'a str, u32);

/// The builder method for the string or the strings of a field.
fn create_string(field: &FieldDef) -> &'static str {
    if field.shared {
        "CreateSharedString"
    } else {
        "CreateString"
    }
}

impl Generator<'_> {
    pub(super) fn gen_unpack(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let object_name = self.object_name(def.name());
        emit!(
            code,
            "  public {object_name} UnPack() {{
    var _o = new {object_name}();
    this.UnPackTo(_o);
    return _o;
  }}
  public void UnPackTo({object_name} _o) {{
"
        );
        for field in live_fields(def) {
            self.gen_unpack_field(def, field, code)?;
        }
        code.push_str("  }\n");
        Ok(())
    }

    fn gen_unpack_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let member = member_name(def, field);
        match ty.base_type {
            BaseType::UType => {}
            BaseType::Struct if def.fixed => {
                emit!(code, "    _o.{member} = this.{member}.UnPack();\n");
            }
            BaseType::Struct => emit!(
                code,
                "    _o.{member} = this.{member}.HasValue ? this.{member}.Value.UnPack() : null;\n"
            ),
            BaseType::Array => {
                let length = ty.fixed_length;
                let unpack = if ty.struct_def.is_some() {
                    ".UnPack()"
                } else {
                    ""
                };
                emit!(code, "    _o.{member} = {};\n", self.new_array(ty)?);
                emit!(
                    code,
                    "    for (var _j = 0; _j < {length}; ++_j) {{ _o.{member}[_j] = this.{member}(_j){unpack}; }}\n"
                );
            }
            BaseType::Vector if ty.element == BaseType::UType => {}
            BaseType::Vector => {
                emit!(
                    code,
                    "    _o.{member} = new {}();\n    for (var _j = 0; _j < this.{member}Length; ++_j) {{",
                    self.object_type(ty)?
                );
                if ty.element == BaseType::Union {
                    code.push('\n');
                    self.gen_unpack_union(self.enum_of(ty)?, def, field, code)?;
                    code.push_str("    }\n");
                } else if ty.struct_def.is_some() {
                    emit!(
                        code,
                        "_o.{member}.Add(this.{member}(_j).HasValue ? this.{member}(_j).Value.UnPack() : null);}}\n"
                    );
                } else {
                    emit!(code, "_o.{member}.Add(this.{member}(_j));}}\n");
                }
            }
            BaseType::Union => self.gen_unpack_union(self.enum_of(ty)?, def, field, code)?,
            _ => emit!(code, "    _o.{member} = this.{member};\n"),
        }
        Ok(())
    }

    fn gen_unpack_union(
        &self,
        union_def: &EnumDef,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let member = member_name(def, field);
        let discriminator = property_name(field) + "Type";
        let value_member = union_value_member(union_def);
        let union_name = self.namespaced_name(&union_def.def);
        let (indent, variable, type_index, call) = if field.ty.is_vector() {
            ("      ", format!("_o_{member}"), "(_j)", "(_j)")
        } else {
            ("    ", format!("_o.{member}"), "", "()")
        };
        let declare = if field.ty.is_vector() { "var " } else { "" };
        emit!(
            code,
            "{indent}{declare}{variable} = new {union_name}Union();\n"
        );
        emit!(
            code,
            "{indent}{variable}.Type = this.{discriminator}{type_index};\n"
        );
        emit!(
            code,
            "{indent}switch (this.{discriminator}{type_index}) {{\n"
        );
        for val in &union_def.vals {
            if is_none(val) {
                emit!(code, "{indent}  default: break;\n");
                continue;
            }
            emit!(code, "{indent}  case {union_name}.{}:\n", val.name);
            let value = if val.union_type.is_string() {
                format!("this.{member}AsString{call}")
            } else {
                let read = format!("this.{member}<{}>{call}", self.type_get(&val.union_type)?);
                format!("{read}.HasValue ? {read}.Value.UnPack() : null")
            };
            emit!(
                code,
                "{indent}    {variable}.{value_member} = {value};\n{indent}    break;\n"
            );
        }
        emit!(code, "{indent}}}\n");
        if field.ty.is_vector() {
            emit!(code, "{indent}_o.{member}.Add({variable});\n");
        }
        Ok(())
    }

    pub(super) fn gen_pack(
        &self,
        def: &StructDef,
        has_create: bool,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let offset_type = self.offset_type(def);
        emit!(
            code,
            "  public static {offset_type} Pack(FlatBufferBuilder builder, {} _o) {{\n    if (_o == null) return default({offset_type});\n",
            self.object_name(def.name())
        );
        for field in live_fields(def) {
            self.gen_pack_variables(def, field, code)?;
        }
        if has_create {
            self.gen_create_call(def, code)?;
        } else {
            self.gen_start_and_end(def, code)?;
        }
        code.push_str("  }\n");
        Ok(())
    }

    /// Generate the statements that prepare the value of a field.
    fn gen_pack_variables(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = field.name();
        let member = member_name(def, field);
        match ty.base_type {
            BaseType::Struct if self.idl.is_table(ty) => emit!(
                code,
                "    var _{name} = _o.{member} == null ? default({}) : {}.Pack(builder, _o.{member});\n",
                self.offset_type(self.struct_of(ty)?),
                self.type_get(ty)?
            ),
            BaseType::Struct if def.fixed => {
                let nested = self.struct_of(ty)?;
                self.gen_struct_pack_variables(nested, &mut vec![(name, 0)], code)?;
            }
            BaseType::String => emit!(
                code,
                "    var _{name} = _o.{member} == null ? default(StringOffset) : builder.{}(_o.{member});\n",
                create_string(field)
            ),
            BaseType::Vector => self.gen_pack_vector(def, field, code)?,
            BaseType::Array if ty.struct_def.is_some() => {
                let nested = self.struct_of(ty)?;
                self.gen_struct_pack_variables(nested, &mut vec![(name, ty.fixed_length)], code)?;
            }
            BaseType::Array => emit!(code, "    var _{name} = _o.{member};\n"),
            BaseType::Union => {
                emit!(
                    code,
                    "    var _{name}_type = _o.{member} == null ? {}.NONE : _o.{member}.Type;\n",
                    self.namespaced_name(&self.enum_of(ty)?.def)
                );
                emit!(
                    code,
                    "    var _{name} = _o.{member} == null ? 0 : {}.Pack(builder, _o.{member});\n",
                    self.object_type(ty)?
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn gen_pack_vector(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = field.name();
        let member = member_name(def, field);
        let property = property_name(field);
        emit!(code, "    var _{name} = default(VectorOffset);\n");
        if self.idl.is_vector_of_struct(ty) {
            emit!(
                code,
                "    if (_o.{member} != null) {{
      Start{property}Vector(builder, _o.{member}.Count);
      for (var _j = _o.{member}.Count - 1; _j >= 0; --_j) {{ {}.Pack(builder, _o.{member}[_j]); }}
      _{name} = builder.EndVector();
    }}
",
                self.type_get(ty)?
            );
            return Ok(());
        }
        // The types of a vector of unions come from the union objects, whose
        // property has no `Type` at the end.
        let source = if ty.element == BaseType::UType {
            member.get(..member.len().saturating_sub(4)).unwrap_or("")
        } else {
            member.as_str()
        };
        let element = match ty.element {
            BaseType::String => Some((
                "StringOffset".to_string(),
                format!("builder.{}(_o.{source}[_j])", create_string(field)),
            )),
            BaseType::Struct => {
                let type_name = self.type_get(ty)?;
                Some((
                    format!("Offset<{type_name}>"),
                    format!("{type_name}.Pack(builder, _o.{source}[_j])"),
                ))
            }
            BaseType::UType => Some((
                self.namespaced_name(&self.enum_of(ty)?.def),
                format!("_o.{source}[_j].Type"),
            )),
            BaseType::Union => Some((
                "int".to_string(),
                format!(
                    "{}Union.Pack(builder,  _o.{source}[_j])",
                    self.namespaced_name(&self.enum_of(ty)?.def)
                ),
            )),
            _ => None,
        };
        emit!(code, "    if (_o.{source} != null) {{\n");
        match element {
            Some((array_type, value)) => {
                emit!(
                    code,
                    "      var __{name} = new {array_type}[_o.{source}.Count];\n"
                );
                emit!(
                    code,
                    "      for (var _j = 0; _j < __{name}.Length; ++_j) {{ __{name}[_j] = {value}; }}\n"
                );
            }
            None => emit!(code, "      var __{name} = _o.{source}.ToArray();\n"),
        }
        emit!(
            code,
            "      _{name} = Create{property}Vector(builder, __{name});\n    }}\n"
        );
        Ok(())
    }

    /// Generate the call of the `Create` method.
    fn gen_create_call(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        emit!(code, "    return Create{}(\n      builder", def.name());
        for field in live_fields(def) {
            let ty = &field.ty;
            let name = field.name();
            let member = member_name(def, field);
            match ty.base_type {
                BaseType::Struct | BaseType::Array if def.fixed && ty.struct_def.is_some() => {
                    let prefix = format!("      _{name}_");
                    self.gen_struct_pack_arguments(self.struct_of(ty)?, &prefix, code)?;
                }
                BaseType::Struct if self.idl.is_struct(ty) => {
                    emit!(code, ",\n      _o.{member}");
                }
                BaseType::Struct
                | BaseType::Array
                | BaseType::Union
                | BaseType::UType
                | BaseType::String
                | BaseType::Vector => emit!(code, ",\n      _{name}"),
                _ => emit!(code, ",\n      _o.{member}"),
            }
        }
        code.push_str(");\n");
        Ok(())
    }

    /// Generate calls that write field by field, for tables without a `Create`
    /// method.
    fn gen_start_and_end(&self, def: &StructDef, code: &mut String) -> Result<(), CodeGenError> {
        let struct_name = def.name();
        emit!(code, "    Start{struct_name}(builder);\n");
        for field in live_fields(def) {
            let ty = &field.ty;
            let name = field.name();
            let property = property_name(field);
            match ty.base_type {
                BaseType::UType => {}
                BaseType::Struct if self.idl.is_struct(ty) => emit!(
                    code,
                    "    Add{property}(builder, {}.Pack(builder, _o.{property}));\n",
                    self.type_get(ty)?
                ),
                BaseType::Union => emit!(
                    code,
                    "    Add{property}Type(builder, _{name}_type);\n    Add{property}(builder, _{name});\n"
                ),
                BaseType::Struct | BaseType::String | BaseType::Array | BaseType::Vector => {
                    emit!(code, "    Add{property}(builder, _{name});\n");
                }
                _ => emit!(code, "    Add{property}(builder, _o.{property});\n"),
            }
        }
        emit!(code, "    return End{struct_name}(builder);\n");
        Ok(())
    }

    /// Generate a variable for each scalar of a nested struct, which is an
    /// array if the struct is in arrays.
    fn gen_struct_pack_variables<'b>(
        &'b self,
        def: &'b StructDef,
        path: &mut Vec<PathPart<'b>>,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let ty = if field.ty.is_array() {
                field.ty.vector_type()
            } else {
                field.ty
            };
            path.push((field.name(), ty.fixed_length));
            if ty.struct_def.is_some() {
                self.gen_struct_pack_variables(self.struct_of(&ty)?, path, code)?;
            } else {
                gen_scalar_pack_variable(&self.type_basic(&ty), path, code);
            }
            path.pop();
        }
        Ok(())
    }

    fn gen_struct_pack_arguments(
        &self,
        def: &StructDef,
        prefix: &str,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let name = format!("{prefix}{}", field.name());
            if field.ty.struct_def.is_some() {
                let nested = self.struct_of(&field.ty)?;
                self.gen_struct_pack_arguments(nested, &format!("{name}_"), code)?;
            } else {
                emit!(code, ",\n{name}");
            }
        }
        Ok(())
    }
}

fn gen_scalar_pack_variable(type_name: &str, path: &[PathPart<'_>], code: &mut String) {
    let variable: String = path.iter().map(|(name, _)| format!("_{name}")).collect();
    let lengths: Vec<String> = path
        .iter()
        .filter(|(_, length)| *length > 0)
        .map(|(_, length)| length.to_string())
        .collect();
    let mut source = "_o".to_string();
    let mut indices = Vec::new();
    for (name, length) in path {
        emit!(source, ".{}", convert_snake(name, Case::UpperCamel));
        if *length > 0 {
            let index = format!("idx{}", indices.len());
            emit!(source, "[{index}]");
            indices.push(index);
        }
    }
    if lengths.is_empty() {
        emit!(code, "    var {variable} = {source};\n");
        return;
    }
    emit!(
        code,
        "    var {variable} = new {type_name}[{}];\n    ",
        lengths.join(",")
    );
    for (index, length) in indices.iter().zip(&lengths) {
        emit!(
            code,
            "for (var {index} = 0; {index} < {length}; ++{index}) {{"
        );
    }
    emit!(
        code,
        "{variable}[{}] = {source};{}\n",
        indices.join(","),
        "}".repeat(indices.len())
    );
}
