//! Classes of the object API.

use super::{accessibility, escape, is_none, live_fields, member_name, Generator};
use crate::codegen::flatc::base::wrap_in_namespace;
use crate::codegen::flatc::model::{BaseType, EnumDef, FieldDef, StructDef, Type};
use crate::codegen::CodeGenError;

/// The member of a union class that holds its value.
pub(super) fn union_value_member(def: &EnumDef) -> &'static str {
    if def.name() == "Value" {
        "Value_"
    } else {
        "Value"
    }
}

/// The fields with a property in the object API. The type of a union is part
/// of the union there.
fn object_fields(def: &StructDef) -> impl Iterator<Item = &FieldDef> {
    live_fields(def).filter(|field| {
        field.ty.base_type != BaseType::UType && field.ty.element != BaseType::UType
    })
}

impl Generator<'_> {
    /// The name of the object API class of a table or struct.
    pub(super) fn object_name(&self, name: &str) -> String {
        let opts = self.idl.opts;
        format!("{}{name}{}", opts.object_prefix, opts.object_suffix)
    }

    pub(super) fn namespaced_object_name(&self, def: &StructDef) -> String {
        let start = if self.idl.opts.cs_global_alias {
            "global::"
        } else {
            ""
        };
        wrap_in_namespace(
            start,
            ".",
            &def.def.namespace,
            &self.object_name(def.name()),
        )
    }

    /// The type of the elements of a field, or of the field itself.
    fn single_object_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        if let Some(def) = self.idl.type_struct(ty) {
            // Upstream replaces the end of the escaped name.
            let type_name = self.type_get(ty)?;
            let qualifier = type_name.strip_suffix(def.name()).unwrap_or_default();
            return Ok(format!("{qualifier}{}", self.object_name(def.name())));
        }
        if ty.base_type == BaseType::Union || ty.element == BaseType::Union {
            return Ok(self.namespaced_name(&self.enum_of(ty)?.def) + "Union");
        }
        self.type_get(ty)
    }

    /// Upstream `GenTypeGet_ObjectAPI`.
    pub(super) fn object_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        let name = self.single_object_type(ty)?;
        Ok(match ty.base_type {
            BaseType::Array => format!("{name}[]"),
            BaseType::Vector => format!("List<{name}>"),
            _ => name,
        })
    }

    /// The expression for a new array.
    pub(super) fn new_array(&self, ty: &Type) -> Result<String, CodeGenError> {
        Ok(format!(
            "new {}[{}]",
            self.single_object_type(ty)?,
            ty.fixed_length
        ))
    }

    /// Generate the class that holds a union.
    pub(super) fn gen_union_object(
        &self,
        def: &EnumDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let name = def.name();
        let escaped = escape(name);
        let access = accessibility(&def.def);
        let member = union_value_member(def);
        let first = def
            .vals
            .first()
            .ok_or_else(|| super::unsupported(&def.def, "a union needs a member"))?;
        emit!(
            code,
            "{access} class {name}Union {{
  public {name} Type {{ get; set; }}
  public object {member} {{ get; set; }}

  public {name}Union() {{
    this.Type = {name}.{};
    this.{member} = null;
  }}

  public T As<T>() where T : class {{ return this.{member} as T; }}
",
            first.name
        );
        for val in def.vals.iter().filter(|val| !is_none(val)) {
            let type_name = self.object_type(&val.union_type)?;
            let access = self
                .idl
                .type_struct(&val.union_type)
                .map_or("public", |target| accessibility(&target.def));
            let val_name = &val.name;
            let argument = val_name.to_ascii_lowercase();
            emit!(
                code,
                "  {access} {type_name} As{val_name}() {{ return this.As<{type_name}>(); }}\n"
            );
            emit!(
                code,
                "  {access} static {name}Union From{val_name}({type_name} _{argument}) {{ return new {name}Union{{ Type = {escaped}.{}, {member} = _{argument} }}; }}\n",
                escape(val_name)
            );
        }
        emit!(
            code,
            "\n  public static int Pack(Google.FlatBuffers.FlatBufferBuilder builder, {name}Union _o) {{\n    switch (_o.Type) {{\n"
        );
        for val in &def.vals {
            if is_none(val) {
                code.push_str("      default: return 0;\n");
                continue;
            }
            let value = if val.union_type.is_string() {
                format!("builder.CreateString(_o.As{}())", val.name)
            } else {
                format!(
                    "{}.Pack(builder, _o.As{}())",
                    self.type_get(&val.union_type)?,
                    val.name
                )
            };
            emit!(
                code,
                "      case {escaped}.{}: return {value}.Value;\n",
                escape(&val.name)
            );
        }
        code.push_str("    }\n  }\n}\n\n");
        if self.idl.opts.cs_gen_json_serializer {
            self.gen_union_json_converter(def, code)?;
        }
        Ok(())
    }

    fn gen_union_json_converter(
        &self,
        def: &EnumDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let union_name = format!("{}Union", def.name());
        let access = accessibility(&def.def);
        let member = union_value_member(def);
        emit!(
            code,
            "{access} class {union_name}_JsonConverter : Newtonsoft.Json.JsonConverter {{
  public override bool CanConvert(System.Type objectType) {{
    return objectType == typeof({union_name}) || objectType == typeof(System.Collections.Generic.List<{union_name}>);
  }}
  public override void WriteJson(Newtonsoft.Json.JsonWriter writer, object value, Newtonsoft.Json.JsonSerializer serializer) {{
    var _olist = value as System.Collections.Generic.List<{union_name}>;
    if (_olist != null) {{
      writer.WriteStartArray();
      foreach (var _o in _olist) {{ this.WriteJson(writer, _o, serializer); }}
      writer.WriteEndArray();
    }} else {{
      this.WriteJson(writer, value as {union_name}, serializer);
    }}
  }}
  public void WriteJson(Newtonsoft.Json.JsonWriter writer, {union_name} _o, Newtonsoft.Json.JsonSerializer serializer) {{
    if (_o == null) return;
    serializer.Serialize(writer, _o.{member});
  }}
  public override object ReadJson(Newtonsoft.Json.JsonReader reader, System.Type objectType, object existingValue, Newtonsoft.Json.JsonSerializer serializer) {{
    var _olist = existingValue as System.Collections.Generic.List<{union_name}>;
    if (_olist != null) {{
      for (var _j = 0; _j < _olist.Count; ++_j) {{
        reader.Read();
        _olist[_j] = this.ReadJson(reader, _olist[_j], serializer);
      }}
      reader.Read();
      return _olist;
    }} else {{
      return this.ReadJson(reader, existingValue as {union_name}, serializer);
    }}
  }}
  public {union_name} ReadJson(Newtonsoft.Json.JsonReader reader, {union_name} _o, Newtonsoft.Json.JsonSerializer serializer) {{
    if (_o == null) return null;
    switch (_o.Type) {{
"
        );
        for val in &def.vals {
            if is_none(val) {
                code.push_str("      default: break;\n");
            } else {
                emit!(
                    code,
                    "      case {}.{}: _o.{member} = serializer.Deserialize<{}>(reader); break;\n",
                    escape(def.name()),
                    escape(&val.name),
                    self.object_type(&val.union_type)?
                );
            }
        }
        code.push_str("    }\n    return _o;\n  }\n}\n\n");
        Ok(())
    }

    /// Generate the class of a table or struct.
    pub(super) fn gen_object_class(
        &self,
        def: &StructDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let json = self.idl.opts.cs_gen_json_serializer;
        let class_name = self.object_name(def.name());
        self.gen_type_head(def, "class", &class_name, code);
        for field in object_fields(def) {
            if json {
                self.gen_json_attributes(def, field, code)?;
            }
            emit!(
                code,
                "  public {}{} {} {{ get; set; }}\n",
                self.object_type(&field.ty)?,
                if field.is_scalar_optional() { "?" } else { "" },
                member_name(def, field)
            );
        }
        emit!(code, "\n  public {class_name}() {{\n");
        for field in object_fields(def) {
            let value = match field.ty.base_type {
                base_type if base_type.is_scalar() => self.default_value(field)?,
                BaseType::Struct if self.idl.is_struct(&field.ty) => {
                    format!("new {}()", self.object_type(&field.ty)?)
                }
                BaseType::Array => self.new_array(&field.ty)?,
                _ => "null".to_string(),
            };
            emit!(code, "    this.{} = {value};\n", member_name(def, field));
        }
        code.push_str("  }\n");
        if self.is_root(def) {
            if json {
                gen_json_methods(&class_name, code);
            }
            gen_binary_methods(def.name(), &class_name, code);
        }
        code.push_str("}\n\n");
        Ok(())
    }

    /// The attributes that map a property to JSON. A union also gets a private
    /// property for its type.
    fn gen_json_attributes(
        &self,
        def: &StructDef,
        field: &FieldDef,
        code: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let field_name = field.name();
        let is_union = self.idl.is_union(ty);
        if is_union {
            let utype = self.namespaced_name(&self.enum_of(ty)?.def);
            let member = member_name(def, field);
            emit!(
                code,
                "  [Newtonsoft.Json.JsonProperty(\"{field_name}_type\")]\n"
            );
            if ty.is_vector() {
                emit!(
                    code,
                    "  private {utype}[] {member}Type {{
    get {{
      if (this.{member} == null) return null;
      var _o = new {utype}[this.{member}.Count];
      for (var _j = 0; _j < _o.Length; ++_j) {{ _o[_j] = this.{member}[_j].Type; }}
      return _o;
    }}
    set {{
      this.{member} = new List<{utype}Union>();
      for (var _j = 0; _j < value.Length; ++_j) {{
        var _o = new {utype}Union();
        _o.Type = value[_j];
        this.{member}.Add(_o);
      }}
    }}
  }}
"
                );
            } else {
                emit!(
                    code,
                    "  private {utype} {member}Type {{
    get {{
      return this.{member} != null ? this.{member}.Type : {utype}.NONE;
    }}
    set {{
      this.{member} = new {utype}Union();
      this.{member}.Type = value;
    }}
  }}
"
                );
            }
        }
        emit!(code, "  [Newtonsoft.Json.JsonProperty(\"{field_name}\")]\n");
        if is_union {
            emit!(
                code,
                "  [Newtonsoft.Json.JsonConverter(typeof({}_JsonConverter))]\n",
                self.single_object_type(ty)?
            );
        }
        if field.def.attributes.has("hash") {
            code.push_str("  [Newtonsoft.Json.JsonIgnore()]\n");
        }
        Ok(())
    }
}

fn gen_json_methods(class_name: &str, code: &mut String) {
    emit!(
        code,
        "
  public static {class_name} DeserializeFromJson(string jsonText) {{
    return Newtonsoft.Json.JsonConvert.DeserializeObject<{class_name}>(jsonText);
  }}
  public string SerializeToJson() {{
    return Newtonsoft.Json.JsonConvert.SerializeObject(this, Newtonsoft.Json.Formatting.Indented);
  }}
"
    );
}

fn gen_binary_methods(name: &str, class_name: &str, code: &mut String) {
    emit!(
        code,
        "  public static {class_name} DeserializeFromBinary(byte[] fbBuffer) {{
    return {name}.GetRootAs{name}(new ByteBuffer(fbBuffer)).UnPack();
  }}
  public byte[] SerializeToBinary() {{
    var fbb = new FlatBufferBuilder(0x10000);
    {name}.Finish{name}Buffer(fbb, {name}.Pack(fbb, this));
    return fbb.DataBuffer.ToSizedArray();
  }}
"
    );
}
