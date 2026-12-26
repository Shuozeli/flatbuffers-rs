//! The object API: mutable classes with `pack` and `unpack`.

use super::super::model::{BaseType, EnumDef, FieldDef, StructDef, Type};
use super::{access, java_dest, source_cast, JavaGenerator};
use crate::codegen::CodeGenError;

/// A step on the way to a value in nested structs: the name of the field, and
/// its length if it is an array, else 0.
type Step<'n> = (&'n str, u32);

impl JavaGenerator<'_> {
    // -- Types -------------------------------------------------------------

    fn union_def(&self, ty: &Type) -> Result<&EnumDef, CodeGenError> {
        self.idl
            .type_enum(ty)
            .ok_or_else(|| CodeGenError::Internal("union without a definition".to_string()))
    }

    /// The type of a value in the object API, without the `[]` of vectors.
    fn object_element_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        if ty.base_type == BaseType::Union || ty.element == BaseType::Union {
            return Ok(self.enum_type(self.union_def(ty)?) + "Union");
        }
        let mut name = self.type_name_dest(ty);
        if let Some(def) = self.idl.type_struct(ty) {
            name.truncate(name.len() - def.name().len());
            name += &self.namer.object_type(def);
        }
        Ok(name)
    }

    fn object_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        let brackets = if ty.is_series() { "[]" } else { "" };
        Ok(self.object_element_type(ty)? + brackets)
    }

    /// The type of the property for a field.
    fn property_type(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let name = self.object_type(&field.ty)?;
        if !field.is_scalar_optional() {
            return Ok(name);
        }
        Ok(match name.as_str() {
            "boolean" => "Boolean",
            "byte" => "Byte",
            "short" => "Short",
            "int" => "Integer",
            "long" => "Long",
            "float" => "Float",
            "double" => "Double",
            other => other,
        }
        .to_string())
    }

    // -- Unions ------------------------------------------------------------

    /// The class that holds a member of a union.
    pub(super) fn union_object(&self, def: &EnumDef) -> Result<String, CodeGenError> {
        let mut out = "import com.google.flatbuffers.FlatBufferBuilder;\n\n".to_string();
        let class = self.namer.type_(def) + "Union";
        let ty = java_dest(&def.underlying_type);
        let none = def
            .vals
            .first()
            .map(|val| self.namer.enum_variant(def, val))
            .unwrap_or_default();
        out += access(&def.def);
        out += &format!(
            "class {class} {{
  private {ty} type;
  private Object value;

  public {ty} getType() {{ return type; }}

  public void setType({ty} type) {{ this.type = type; }}

  public Object getValue() {{ return value; }}

  public void setValue(Object value) {{ this.value = value; }}

  public {class}() {{
    this.type = {none};
    this.value = null;
  }}

"
        );
        let mut cases = String::new();
        for val in &def.vals {
            let ty = &val.union_type;
            if ty.base_type == BaseType::None {
                continue;
            }
            let member = self.object_type(ty)?;
            let access = self
                .idl
                .type_struct(ty)
                .map_or("public ", |def| access(&def.def));
            out += &format!(
                "  {}{member} as{}() {{ return ({member}) value; }}\n",
                access, val.name
            );
            let pack = if ty.is_string() {
                "builder.createString(".to_string()
            } else {
                self.type_get(ty) + ".pack(builder, "
            };
            cases += &format!(
                "      case {}: return {pack}_o.as{}());\n",
                self.namer.enum_variant(def, val),
                val.name
            );
        }
        out += &format!(
            "
  public static int pack(FlatBufferBuilder builder, {class} _o) {{
    switch (_o.type) {{
{cases}      default: return 0;
    }}
  }}
}}

"
        );
        Ok(out)
    }

    // -- Object classes ----------------------------------------------------

    /// The class that holds the values of a table or struct.
    pub(super) fn struct_object(&self, def: &StructDef) -> Result<String, CodeGenError> {
        let class = self.namer.object_type(def);
        let mut fields = String::new();
        let mut accessors = String::new();
        let mut defaults = String::new();
        for field in properties(def) {
            let ty = self.property_type(field)?;
            let name = self.namer.field(field);
            let check = if field.ty.is_array() {
                format!(
                    "if ({name} != null && {name}.length == {}) ",
                    field.ty.fixed_length
                )
            } else {
                String::new()
            };
            fields += &format!("  private {ty} {name};\n");
            accessors += &format!(
                "  public {ty} {}() {{ return {name}; }}\n\n",
                self.namer.method2("get", field)
            );
            accessors += &format!(
                "  public void {}({ty} {name}) {{ {check}this.{name} = {name}; }}\n\n",
                self.namer.method2("set", field)
            );
            let default = if field.is_scalar_optional() {
                "null".to_string()
            } else if field.is_scalar() {
                self.default_value(field)?
            } else if self.idl.is_struct(&field.ty) {
                format!("new {ty}()")
            } else if field.ty.is_array() {
                let element = self.object_element_type(&field.ty)?;
                format!("new {element}[{}]", field.ty.fixed_length)
            } else {
                "null".to_string()
            };
            defaults += &format!("    this.{name} = {default};\n");
        }
        let mut out = access(&def.def).to_string();
        out += &format!(
            "class {class} {{\n{fields}\n{accessors}\n  public {class}() {{\n{defaults}  }}\n"
        );
        if self.is_root(def) {
            let table = self.namer.type_(def);
            out += &format!(
                "  public static {class} deserializeFromBinary(byte[] fbBuffer) {{
    return {table}.{}(ByteBuffer.wrap(fbBuffer)).unpack();
  }}
  public byte[] serializeToBinary() {{
    FlatBufferBuilder fbb = new FlatBufferBuilder();
    {table}.{}(fbb, {table}.pack(fbb, this));
    return fbb.sizedByteArray();
  }}
",
                self.legacy_method("getRootAs", def, ""),
                self.legacy_method("finish", def, "Buffer")
            );
        }
        out += "}\n\n";
        Ok(out)
    }

    // -- Unpack ------------------------------------------------------------

    pub(super) fn pack_unpack(
        &self,
        def: &StructDef,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        let class = self.namer.object_type(def);
        *out += &format!(
            "  public {class} unpack() {{
    {class} _o = new {class}();
    unpackTo(_o);
    return _o;
  }}
  public void unpackTo({class} _o) {{
"
        );
        for field in properties(def) {
            self.unpack_field(def, field, out)?;
        }
        *out += &format!(
            "  }}
  public static int pack(FlatBufferBuilder builder, {class} _o) {{
    if (_o == null) return 0;
"
        );
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.pack_value(def, field, out)?;
        }
        if self.has_create(def) {
            self.pack_with_create(def, out);
        } else {
            self.pack_with_start(def, out);
        }
        *out += "  }\n";
        Ok(())
    }

    fn unpack_field(
        &self,
        def: &StructDef,
        field: &FieldDef,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let accessor = self.namer.method(field);
        let variable = format!("_{}", self.namer.variable2("o", field));
        let get = self.namer.method2("get", field);
        let set = self.namer.method2("set", field);
        let property = self.property_type(field)?;
        let has_struct_def = ty.struct_def.is_some();
        match ty.base_type {
            BaseType::Struct => {
                let is_struct = self.idl.is_struct(ty);
                if def.fixed && is_struct {
                    *out += &format!("    {accessor}().unpackTo(_o.{get}());\n");
                    return Ok(());
                }
                let copy = if is_struct {
                    format!("{accessor}().unpackTo(_o.{get}())")
                } else {
                    format!("_o.{set}({accessor}().unpack())")
                };
                *out +=
                    &format!("    if ({accessor}() != null) {copy};\n    else _o.{set}(null);\n");
                return Ok(());
            }
            BaseType::Array => {
                let unpack = if has_struct_def { ".unpack()" } else { "" };
                *out += &format!(
                    "    {property} {variable} = _o.{get}();
    for (int _j = 0; _j < {}; ++_j) {{ {variable}[_j] = {accessor}(_j){unpack}; }}
",
                    ty.fixed_length
                );
                return Ok(());
            }
            BaseType::Vector if ty.element == BaseType::Union => {
                let element = self.object_element_type(ty)?;
                *out += &format!(
                    "    {property} {variable} = new {element}[{accessor}Length()];
    for (int _j = 0; _j < {accessor}Length(); ++_j) {{
"
                );
                self.unpack_union(self.union_def(ty)?, &element, &accessor, true, out);
                *out += "    }\n";
            }
            BaseType::Vector => {
                let element = self.object_element_type(ty)?;
                let length = self.method_with_suffix(field, "length");
                let value = if has_struct_def {
                    format!("({accessor}(_j) != null ? {accessor}(_j).unpack() : null)")
                } else {
                    format!("{accessor}(_j)")
                };
                *out += &format!(
                    "    {property} {variable} = new {element}[{length}()];
    for (int _j = 0; _j < {length}(); ++_j) {{{variable}[_j] = {value};}}
"
                );
            }
            BaseType::Union => {
                self.unpack_union(self.union_def(ty)?, &property, &accessor, false, out);
            }
            _ => {
                let value = if field.is_scalar_optional() {
                    let has = self.namer.method2("has", field);
                    format!("{has}() ? {accessor}() : null")
                } else {
                    format!("{accessor}()")
                };
                *out += &format!("    {property} {variable} = {value};\n");
            }
        }
        *out += &format!("    _o.{set}({variable});\n");
        Ok(())
    }

    fn method_with_suffix(&self, field: &FieldDef, suffix: &str) -> String {
        self.namer.method(&format!("{}_{suffix}", field.name()))
    }

    fn unpack_union(
        &self,
        def: &EnumDef,
        class: &str,
        accessor: &str,
        is_vector: bool,
        out: &mut String,
    ) {
        let base = format!("_{}", self.namer.variable2("o", accessor));
        let (indent, variable, index, index_argument) = if is_vector {
            ("      ", format!("{base}Element"), "_j", ", _j")
        } else {
            ("    ", base.clone(), "", "")
        };
        let ty = java_dest(&def.underlying_type);
        let mut lines = vec![
            format!("{class} {variable} = new {class}();"),
            format!("{ty} {variable}Type = {accessor}Type({index});"),
            format!("{variable}.setType({variable}Type);"),
            format!("com.google.flatbuffers.Table {variable}Value;"),
            format!("switch ({variable}Type) {{"),
        ];
        for val in &def.vals {
            // Accessors for unions can only return tables.
            if !self.idl.is_table(&val.union_type) {
                continue;
            }
            let member = self.type_get(&val.union_type);
            lines.extend([
                format!(
                    "  case {}:",
                    self.prefixed(&self.namer.namespaced_enum_variant(def, val))
                ),
                format!("    {variable}Value = {accessor}(new {member}(){index_argument});"),
                format!(
                    "    {variable}.setValue({variable}Value != null ? \
                     (({member}) {variable}Value).unpack() : null);"
                ),
                "    break;".to_string(),
            ]);
        }
        lines.extend(["  default: break;".to_string(), "}".to_string()]);
        if is_vector {
            lines.push(format!("{base}[_j] = {variable};"));
        }
        for line in lines {
            *out += &format!("{indent}{line}\n");
        }
    }

    // -- Pack --------------------------------------------------------------

    /// What has to be done before the table or struct can be started.
    fn pack_value(
        &self,
        def: &StructDef,
        field: &FieldDef,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.namer.field(field);
        let get = self.namer.method2("get", field);
        match ty.base_type {
            BaseType::Struct | BaseType::Array if def.fixed => {
                if let Some(nested) = self.idl.type_struct(ty) {
                    let mut path = vec![(field.name(), ty.fixed_length)];
                    self.unpack_nested_struct(nested, &mut path, out);
                } else {
                    *out += &format!("    {} _{name} = _o.{get}();\n", self.object_type(ty)?);
                }
            }
            BaseType::Struct if self.idl.is_table(ty) => {
                *out += &format!(
                    "    int _{} = _o.{get}() == null ? 0 : {}.pack(builder, _o.{get}());\n",
                    self.namer.variable(field),
                    self.type_get(ty)
                );
            }
            BaseType::String => {
                *out += &format!(
                    "    int _{name} = _o.{get}() == null ? 0 : \
                     builder.createString(_o.{get}());\n"
                );
            }
            BaseType::Vector if self.idl.is_struct(&ty.vector_type()) => {
                self.pack_struct_vector(field, out)?;
            }
            BaseType::Vector => self.pack_vector(field, out)?,
            BaseType::Union => {
                let def = self.union_def(ty)?;
                let class = self.enum_type(def);
                *out += &format!(
                    "    {} _{name}Type = _o.{get}() == null ? {class}.NONE : \
                     _o.{get}().getType();\n",
                    java_dest(&def.underlying_type)
                );
                *out += &format!(
                    "    int _{name} = _o.{get}() == null ? 0 : \
                     {class}Union.pack(builder, _o.{get}());\n"
                );
            }
            _ => {}
        }
        Ok(())
    }

    fn pack_vector(&self, field: &FieldDef, out: &mut String) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.namer.field(field);
        // The types of a vector of unions are part of the union objects.
        let property = match ty.element {
            BaseType::UType => name.strip_suffix("Type").unwrap_or(&name),
            _ => &name,
        };
        let get = self.namer.method2("get", property);
        // The type of the array to write, the type of the elements to copy into
        // it, and how.
        let copy = match ty.element {
            BaseType::String => Some(("int", "String".into(), "builder.createString(_e)".into())),
            BaseType::Struct => Some((
                "int",
                self.object_element_type(ty)?,
                format!("{}.pack(builder, _e)", self.type_get(ty)),
            )),
            BaseType::UType => {
                let def = self.union_def(ty)?;
                Some((
                    java_dest(&def.underlying_type),
                    format!("{}Union", def.name()),
                    format!("_o.{get}()[_j].getType()"),
                ))
            }
            BaseType::Union => {
                let class = self.object_element_type(ty)?;
                let pack = format!("{class}.pack(builder,  _o.{get}()[_j])");
                Some(("int", class, pack))
            }
            BaseType::UChar => Some(("byte", "int".into(), "(byte) _e".into())),
            _ => None,
        };
        *out += &format!("    int _{name} = 0;\n    if (_o.{get}() != null) {{\n");
        let array = match copy {
            Some((array_type, element_type, value)) => {
                *out += &format!(
                    "      {array_type}[] __{name} = new {array_type}[_o.{get}().length];
      int _j = 0;
      for ({element_type} _e : _o.{get}()) {{ __{name}[_j] = {value}; _j++;}}
"
                );
                format!("__{name}")
            }
            None => format!("_o.{get}()"),
        };
        *out += &format!(
            "      _{name} = {}Vector(builder, {array});\n    }}\n",
            self.namer.method2("create", field)
        );
        Ok(())
    }

    /// Structs are written into the vector itself.
    fn pack_struct_vector(&self, field: &FieldDef, out: &mut String) -> Result<(), CodeGenError> {
        let name = self.namer.field(field);
        let variable = format!("_{}", self.namer.variable2("o", field));
        *out += &format!(
            "    int _{name} = 0;
    {}[] {variable} = _o.{}();
    if ({variable} != null) {{
      int _unused_offset = 0;
      {}Vector(builder, {variable}.length);
      for (int _j = {variable}.length - 1; _j >=0; _j--) {{ _unused_offset = {}.pack(builder, {variable}[_j]);}}
      _{name} = builder.endVector();
    }}
",
            self.object_element_type(&field.ty)?,
            self.namer.method2("get", field),
            self.namer.method2("start", field),
            self.type_get(&field.ty)
        );
        Ok(())
    }

    /// Read all scalars of nested structs into variables. Those of arrays of
    /// structs become (nested) arrays.
    fn unpack_nested_struct<'n>(
        &'n self,
        def: &'n StructDef,
        path: &mut Vec<Step<'n>>,
        out: &mut String,
    ) {
        for field in &def.fields {
            let single = super::single(&field.ty);
            path.push((field.name(), field.ty.fixed_length));
            if let Some(nested) = self.idl.type_struct(&single) {
                self.unpack_nested_struct(nested, path, out);
            } else {
                *out += &self.nested_struct_variable(&single, path);
            }
            path.pop();
        }
    }

    fn nested_struct_variable(&self, ty: &Type, path: &[Step<'_>]) -> String {
        let java_type = ty.base_type.java_type();
        let name: String = path
            .iter()
            .map(|(name, _)| format!("_{}", self.namer.variable(*name)))
            .collect();
        let mut value = "_o".to_string();
        let mut lengths = Vec::new();
        for (name, length) in path {
            value += &format!(".{}()", self.namer.method2("get", *name));
            if *length > 0 {
                value += &format!("[idx{}]", lengths.len());
                lengths.push(length);
            }
        }
        if lengths.is_empty() {
            return format!("    {java_type} {name} = {}{value};\n", source_cast(ty));
        }
        let mut brackets = String::new();
        let mut sizes = String::new();
        let mut loops = String::new();
        let mut index = String::new();
        for (i, length) in lengths.iter().enumerate() {
            brackets += "[]";
            sizes += &format!("[{length}]");
            loops += &format!("for (int idx{i} = 0; idx{i} < {length}; ++idx{i}) {{");
            index += &format!("[idx{i}]");
        }
        format!(
            "    {java_type}{brackets} {name} = new {java_type}{sizes};\n    \
             {loops}{name}{index} = {value};{}\n",
            "}".repeat(lengths.len())
        )
    }

    /// Finish `pack` for types that can be created in one call.
    fn pack_with_create(&self, def: &StructDef, out: &mut String) {
        *out += &format!(
            "    return {}(\n      builder",
            self.legacy_method("create", def, "")
        );
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let name = self.namer.field(field);
            let nested = self.idl.type_struct(&field.ty).filter(|_| def.fixed);
            if let Some(nested) = nested {
                self.nested_struct_arguments(nested, &format!("_{name}_"), out);
            } else if field.is_scalar() && field.ty.base_type != BaseType::UType {
                *out += &format!(",\n      _o.{}()", self.namer.method2("get", field));
            } else {
                *out += &format!(",\n      _{name}");
            }
        }
        *out += ");\n";
    }

    fn nested_struct_arguments(&self, def: &StructDef, prefix: &str, out: &mut String) {
        for field in &def.fields {
            let name = format!("{prefix}{}", self.namer.field(field));
            if let Some(nested) = self.idl.type_struct(&field.ty) {
                self.nested_struct_arguments(nested, &format!("{name}_"), out);
            } else {
                *out += &format!(",\n      {name}");
            }
        }
    }

    /// Finish `pack` for tables that need one call per field.
    fn pack_with_start(&self, def: &StructDef, out: &mut String) {
        *out += &format!("    {}(builder);\n", self.legacy_method("start", def, ""));
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            let argument = format!("_{}", self.namer.variable(field));
            let get = self.namer.method2("get", field);
            let add = self.namer.method2("add", field);
            *out += &match field.ty.base_type {
                BaseType::UType => continue,
                BaseType::Union => format!(
                    "    {add}Type(builder, {argument}Type);\n    {add}(builder, {argument});\n"
                ),
                BaseType::Struct if self.idl.is_struct(&field.ty) => format!(
                    "    {add}(builder, {}.pack(builder, _o.{get}()));\n",
                    self.type_get(&field.ty)
                ),
                base_type if !base_type.is_scalar() => {
                    format!("    {add}(builder, {argument});\n")
                }
                _ if field.is_scalar_optional() => {
                    format!("    if (_o.{get}() != null) {{ {add}(builder, _o.{get}()); }}\n")
                }
                _ => format!("    {add}(builder, _o.{get}());\n"),
            };
        }
        *out += &format!(
            "    return {}(builder);\n",
            self.legacy_method("end", def, "")
        );
    }
}

/// The fields that have a property. The type of a union is part of its value.
fn properties(def: &StructDef) -> impl Iterator<Item = &FieldDef> {
    def.fields.iter().filter(|field| {
        !field.deprecated
            && field.ty.base_type != BaseType::UType
            && field.ty.element != BaseType::UType
    })
}
