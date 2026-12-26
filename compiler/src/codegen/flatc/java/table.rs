//! Readers and builders of tables and structs.

use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::{
    access, buffer_suffix, capitalized, comment, destination_cast, destination_mask, java_dest,
    key_field, single, source_cast, JavaGenerator,
};
use crate::codegen::CodeGenError;

const BUILDER: &str = "FlatBufferBuilder builder";

impl JavaGenerator<'_> {
    pub(super) fn gen_struct(&self, def: &StructDef) -> Result<String, CodeGenError> {
        let mut out = String::new();
        let class = self.namer.type_(def);
        comment(&def.def.doc_comment, &mut out, "");
        if self.idl.opts.gen_generated {
            out += "@javax.annotation.Generated(value=\"flatc\")\n";
        }
        out += "@SuppressWarnings(\"unused\")\n";
        out += access(&def.def);
        let base = if def.fixed {
            "Struct"
        } else {
            "com.google.flatbuffers.Table"
        };
        out += &format!("final class {class} extends {base} {{\n");
        if !def.fixed {
            self.root_accessors(def, &mut out);
        }
        out += "  public void __init(int _i, ByteBuffer _bb) { __reset(_i, _bb); }\n";
        out += &format!(
            "  public {class} __assign(int _i, ByteBuffer _bb) {{ __init(_i, _bb); return this; }}\n\n"
        );
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.field_accessors(def, field, &mut out)?;
        }
        out += "\n";
        if def.fixed {
            self.struct_constructor(def, &mut out);
        } else {
            self.table_builder(def, &mut out)?;
            if def.has_key {
                self.key_functions(def, key_field(def)?, &mut out);
            }
        }
        self.vector_class(def, &mut out);
        if self.idl.opts.generate_object_based_api {
            self.pack_unpack(def, &mut out)?;
        }
        out += "}\n\n";
        Ok(out)
    }

    pub(super) fn is_root(&self, def: &StructDef) -> bool {
        self.idl.root().is_some_and(|root| std::ptr::eq(root, def))
    }

    fn root_accessors(&self, def: &StructDef, out: &mut String) {
        let class = self.namer.type_(def);
        let method = self.legacy_method("getRootAs", def, "");
        // A compile error if the runtime has another version.
        *out += "  public static void ValidateVersion() { Constants.FLATBUFFERS_26_12_11(); }\n";
        *out += &format!(
            "  public static {class} {method}(ByteBuffer _bb) {{ return {method}(_bb, new {class}()); }}\n"
        );
        *out += &format!(
            "  public static {class} {method}(ByteBuffer _bb, {class} obj) {{ \
             _bb.order(ByteOrder.LITTLE_ENDIAN); \
             return (obj.__assign(_bb.getInt(_bb.position()) + _bb.position(), _bb)); }}\n"
        );
        let identifier = &self.idl.file_identifier;
        if self.is_root(def) && !identifier.is_empty() {
            *out += &format!(
                "  public static boolean {} {{ return __has_identifier(_bb, \"{identifier}\"); }}\n",
                self.legacy_method("", def, "BufferHasIdentifier(ByteBuffer _bb)")
            );
        }
    }

    // -- Readers -----------------------------------------------------------

    /// The function that reads a value of type `ty`.
    fn getter(&self, ty: &Type) -> String {
        match ty.base_type {
            BaseType::String => "__string".to_string(),
            BaseType::Struct => "__struct".to_string(),
            BaseType::Union => "__union".to_string(),
            BaseType::Vector | BaseType::Array => self.getter(&ty.vector_type()),
            BaseType::Bool => "0!=bb.get".to_string(),
            base_type => format!("bb.get{}", buffer_suffix(base_type)),
        }
    }

    fn field_accessors(
        &self,
        def: &StructDef,
        field: &FieldDef,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let offset = field.offset;
        let name = self.namer.field(field);
        let type_name = self.type_get(ty);
        let is_object = !single(ty).base_type.is_scalar();
        let nullable =
            if self.idl.opts.gen_nullable && is_object && !ty.is_vector() && !field.is_required() {
                " @Nullable "
            } else {
                ""
            };
        let pure = if self.idl.opts.java_checkerframework && is_object {
            " @Pure "
        } else {
            ""
        };
        let start = format!(
            "  public {nullable}{pure}{} {name}",
            self.type_name_dest(ty)
        );
        // Tables look up the position of the field first.
        let lookup = format!(" {{ int o = __offset({offset}); return o != 0 ? ");
        comment(&field.def.doc_comment, out, "  ");

        if ty.base_type == BaseType::Struct {
            *out += &format!("{start}() {{ return {name}(new {type_name}()); }}\n");
        } else if ty.is_series() && ty.element == BaseType::Struct {
            *out += &format!("{start}(int j) {{ return {name}(new {type_name}(), j); }}\n");
        }
        if field.is_scalar_optional() {
            *out += &format!(
                "  public boolean {}() {{ return 0 != __offset({offset}); }}\n",
                self.namer.method2("has", field)
            );
        }

        let read = format!("{}{}", destination_cast(ty), self.getter(ty));
        let mask = destination_mask(ty);
        *out += &start;
        *out += &match ty.base_type {
            base_type if base_type.is_scalar() => {
                if def.fixed {
                    format!("() {{ return {read}(bb_pos + {offset}){mask}")
                } else {
                    let default = self.default_value(field)?;
                    format!("(){lookup}{read}(o + bb_pos){mask} : {default}")
                }
            }
            BaseType::Struct if def.fixed => {
                format!("({type_name} obj) {{ return obj.__assign(bb_pos + {offset}, bb)")
            }
            BaseType::Struct => {
                let position = self.indirect(ty, "o + bb_pos");
                format!("({type_name} obj){lookup}obj.__assign({position}, bb) : null")
            }
            BaseType::String => format!("(){lookup}{read}(o + bb_pos) : null"),
            BaseType::Vector | BaseType::Array => {
                let element = ty.vector_type();
                let (object, read) = match element.base_type {
                    BaseType::Struct => (format!("{type_name} obj, "), "obj.__assign(".to_string()),
                    BaseType::Union => (format!("{type_name} obj, "), format!("{read}(obj, ")),
                    _ => (String::new(), format!("{read}(")),
                };
                let size = self.idl.inline_size(&element);
                let (lookup, base, absent) = if ty.is_array() {
                    (" { return ", format!("bb_pos + {offset}"), "")
                } else {
                    let absent = match ty.element {
                        BaseType::Bool => " : false",
                        element if element.is_scalar() => " : 0",
                        _ => " : null",
                    };
                    (lookup.as_str(), "__vector(o)".to_string(), absent)
                };
                let index = format!("{base} + j * {size}");
                let index = if element.base_type == BaseType::Struct {
                    self.indirect(&element, &index) + ", bb"
                } else {
                    index
                };
                format!("({object}int j){lookup}{read}{index}){mask}{absent}")
            }
            BaseType::Union => format!("({type_name} obj){lookup}{read}(obj, o + bb_pos) : null"),
            _ => {
                return Err(CodeGenError::Internal(format!(
                    "field '{}' has a type without an accessor",
                    field.name()
                )))
            }
        };
        *out += "; }\n";

        if ty.is_vector() {
            self.vector_accessors(field, &lookup, out);
        }
        let bytes_size = match ty.base_type {
            BaseType::String => Some(1),
            BaseType::Vector if ty.element.is_scalar() => {
                Some(self.idl.inline_size(&ty.vector_type()))
            }
            _ => None,
        };
        if let Some(size) = bytes_size {
            *out += &format!(
                "  public ByteBuffer {name}AsByteBuffer() {{ \
                 return __vector_as_bytebuffer({offset}, {size}); }}\n"
            );
            *out += &format!(
                "  public ByteBuffer {name}InByteBuffer(ByteBuffer _bb) {{ \
                 return __vector_in_bytebuffer(_bb, {offset}, {size}); }}\n"
            );
        }
        if let Some(nested) = field.nested_flatbuffer {
            let nested = self.idl.struct_def(nested);
            let nested_type = self.struct_type(nested);
            let method = format!("{name}As{}", nested.name());
            *out += &format!(
                "  public {nested_type} {method}() {{ return {method}(new {nested_type}()); }}\n"
            );
            *out += &format!(
                "  public {nested_type} {method}({nested_type} obj){lookup}\
                 obj.__assign(__indirect(__vector(o)), bb) : null; }}\n"
            );
        }
        let is_union = self.idl.type_enum(ty).is_some_and(|def| def.is_union);
        if self.idl.opts.mutable_buffer && !is_object && !is_union {
            self.mutator(def, field, out);
        }
        if self.idl.opts.java_primitive_has_method && ty.base_type.is_scalar() && !def.fixed {
            *out += &format!(
                "  public static final int VT_{} = {offset};\n",
                self.namer.constant(field)
            );
        }
        Ok(())
    }

    fn indirect(&self, ty: &Type, index: &str) -> String {
        if self.idl.is_struct(ty) {
            index.to_string()
        } else {
            format!("__indirect({index})")
        }
    }

    fn vector_accessors(&self, field: &FieldDef, lookup: &str, out: &mut String) {
        let element = field.ty.vector_type();
        *out += &format!(
            "  public int {}Length(){lookup}__vector_len(o) : 0; }}\n",
            self.namer.field(field)
        );
        let table = self.idl.type_struct(&element).filter(|def| !def.fixed);
        let key = table.and_then(|def| def.fields.iter().find(|field| field.key));
        if let (Some(table), Some(key)) = (table, key) {
            let class = self.struct_type(table);
            let method = format!("{}ByKey", self.namer.method(field));
            let key_type = self.type_name_dest(&key.ty);
            for (parameter, object) in [(String::new(), "null"), (format!("{class} obj, "), "obj")]
            {
                *out += &format!(
                    "  public {class} {method}({parameter}{key_type} key){lookup}\
                     {class}.__lookup_by_key({object}, __vector(o), key, bb) : null; }}\n"
                );
            }
        }

        let type_name = self.type_get(&element);
        let class = match element.base_type {
            base_type if base_type.is_scalar() => capitalized(&type_name) + "Vector",
            BaseType::String => "StringVector".to_string(),
            BaseType::Union => "UnionVector".to_string(),
            _ => type_name + ".Vector",
        };
        let size = if element.base_type.is_scalar() {
            String::new()
        } else {
            format!("{}, ", self.idl.inline_size(&element))
        };
        let method = self.namer.field2(field, "vector");
        *out += &format!("  public {class} {method}() {{ return {method}(new {class}()); }}\n");
        *out += &format!(
            "  public {class} {method}({class} obj){lookup}\
             obj.__assign(__vector(o), {size}bb) : null; }}\n"
        );
    }

    fn mutator(&self, def: &StructDef, field: &FieldDef, out: &mut String) {
        let ty = &field.ty;
        let value_type = single(ty);
        let offset = field.offset;
        let is_bool = value_type.base_type == BaseType::Bool;
        // Upstream does not escape the name, and the code does not compile.
        let parameter = self.namer.escape_keyword(field.name());
        let value = if is_bool {
            format!("(byte)({parameter} ? 1 : 0)")
        } else {
            parameter.clone()
        };
        let suffix = if is_bool {
            String::new()
        } else {
            buffer_suffix(value_type.base_type)
        };
        let mut position = if def.fixed {
            format!("bb_pos + {offset}")
        } else if ty.is_vector() {
            "__vector(o)".to_string()
        } else {
            "o + bb_pos".to_string()
        };
        let mut index = "";
        if ty.is_series() {
            index = "int j, ";
            position += &format!(" + j * {}", self.idl.inline_size(&value_type));
        }
        let put = format!("bb.put{suffix}({position}, {}{value});", source_cast(ty));
        let (return_type, body) = if def.fixed {
            ("void", put)
        } else {
            (
                "boolean",
                format!(
                    "int o = __offset({offset}); if (o != 0) {{ {put} return true; }} \
                     else {{ return false; }}"
                ),
            )
        };
        *out += &format!(
            "  public {return_type} {}({index}{} {parameter}) {{ {body} }}\n",
            self.namer.method2("mutate", field),
            self.type_name_dest(&value_type)
        );
    }

    // -- Struct constructors -----------------------------------------------

    fn struct_constructor(&self, def: &StructDef, out: &mut String) {
        *out += &format!(
            "  public static int create{}({BUILDER}",
            self.namer.type_(def)
        );
        self.struct_args(def, "", 0, out);
        *out += ") {\n";
        self.struct_body(def, "", 0, out);
        *out += "    return builder.offset();\n  }\n";
    }

    /// Parameters for all fields, including those of nested structs.
    fn struct_args(&self, def: &StructDef, prefix: &str, arrays: usize, out: &mut String) {
        for field in &def.fields {
            let arrays = arrays + usize::from(field.ty.is_array());
            if let Some(nested) = self.idl.type_struct(&field.ty) {
                self.struct_args(nested, &format!("{prefix}{}_", field.name()), arrays, out);
            } else {
                *out += &format!(
                    ", {}{} {prefix}{}",
                    self.type_name_dest(&field.ty),
                    "[]".repeat(arrays),
                    self.namer.field(field)
                );
            }
        }
    }

    /// Write the struct back to front, with explicit padding. `arrays` counts
    /// the enclosing loops.
    fn struct_body(&self, def: &StructDef, prefix: &str, arrays: usize, out: &mut String) {
        let indent = "  ".repeat(arrays + 2);
        *out += &format!(
            "{indent}builder.prep({}, {});\n",
            def.minalign, def.bytesize
        );
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                *out += &format!("{indent}builder.pad({});\n", field.padding);
            }
            let is_array = field.ty.is_array();
            let inner = arrays + usize::from(is_array);
            if is_array {
                *out += &format!(
                    "{indent}for (int _idx{arrays} = {}; _idx{arrays} > 0; _idx{arrays}--) {{\n",
                    field.ty.fixed_length
                );
            }
            if let Some(nested) = self.idl.type_struct(&field.ty) {
                self.struct_body(nested, &format!("{prefix}{}_", field.name()), inner, out);
            } else {
                let ty = single(&field.ty);
                let index: String = (0..inner).map(|i| format!("[_idx{i}-1]")).collect();
                *out += &format!(
                    "{}builder.put{}({}{prefix}{}{index});\n",
                    "  ".repeat(inner + 2),
                    builder_method(self.idl.is_struct(&ty), &ty),
                    source_cast(&ty),
                    self.namer.variable(field)
                );
            }
            if is_array {
                *out += &format!("{indent}}}\n");
            }
        }
    }

    // -- Table builders ----------------------------------------------------

    /// Whether `createX` exists. It cannot write inline structs, and the JVM
    /// limits the number of parameters.
    pub(super) fn has_create(&self, def: &StructDef) -> bool {
        let fields = || def.fields.iter().filter(|field| !field.deprecated);
        def.fixed
            || ((1..127).contains(&fields().count())
                && !fields().any(|field| self.idl.is_struct(&field.ty)))
    }

    /// Name of the parameter for a field, which is an offset if not a scalar.
    fn argument(&self, field: &FieldDef) -> String {
        let suffix = if field.is_scalar() { "" } else { "Offset" };
        self.namer.field(field) + suffix
    }

    fn table_builder(&self, def: &StructDef, out: &mut String) -> Result<(), CodeGenError> {
        let class = self.namer.type_(def);
        let count = def.fields.len();
        if self.has_create(def) {
            self.table_constructor(def, out);
        }
        *out += &format!(
            "  public static void start{class}({BUILDER}) {{ builder.startTable({count}); }}\n"
        );
        for (position, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            let ty = &field.ty;
            let argument = self.argument(field);
            let cast = if field.is_scalar() {
                source_cast(ty)
            } else {
                ""
            };
            let add = if field.key || field.is_scalar_optional() {
                // Written even if it is the default of the builder. Upstream
                // drops an optional 0, which then reads as absent.
                format!("({cast}{argument}); builder.slot({position})")
            } else {
                let default = self.default_value(field)?;
                format!("({position}, {cast}{argument}, {cast}{default})")
            };
            *out += &format!(
                "  public static void {}({BUILDER}, {} {argument}) {{ builder.add{}{add}; }}\n",
                self.namer.method2("add", field),
                java_dest(ty),
                builder_method(self.idl.is_struct(ty), ty)
            );
            if ty.is_vector() {
                self.vector_builder(field, out);
            }
        }
        *out += &format!(
            "  public static int {}({BUILDER}) {{\n    int o = builder.endTable();\n",
            self.legacy_method("end", def, "")
        );
        for field in &def.fields {
            if !field.deprecated && field.is_required() {
                *out += &format!(
                    "    builder.required(o, {});  // {}\n",
                    field.offset,
                    field.name()
                );
            }
        }
        *out += "    return o;\n  }\n";
        if self.is_root(def) {
            let identifier = &self.idl.file_identifier;
            let identifier = if identifier.is_empty() {
                String::new()
            } else {
                format!(", \"{identifier}\"")
            };
            for finish in ["finish", "finishSizePrefixed"] {
                *out += &format!(
                    "  public static void {}({BUILDER}, int offset) {{ \
                     builder.{finish}(offset{identifier}); }}\n",
                    self.legacy_method(finish, def, "Buffer")
                );
            }
        }
        Ok(())
    }

    fn table_constructor(&self, def: &StructDef, out: &mut String) {
        let class = self.namer.type_(def);
        *out += &format!(
            "  public static int {}({BUILDER}",
            self.legacy_method("create", def, "")
        );
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            *out += &format!(",\n      {} {}", java_dest(&field.ty), self.argument(field));
        }
        *out += &format!(") {{\n    builder.startTable({});\n", def.fields.len());
        // Large fields first, to need less padding.
        let sizes: &[usize] = if def.sortbysize { &[8, 4, 2, 1] } else { &[0] };
        for size in sizes {
            for field in def.fields.iter().rev() {
                let has_size = !def.sortbysize || *size == field.ty.base_type.size_of();
                if !field.deprecated && has_size {
                    *out += &format!(
                        "    {class}.{}(builder, {});\n",
                        self.namer.method2("add", field),
                        self.argument(field)
                    );
                }
            }
        }
        *out += &format!(
            "    return {class}.{}(builder);\n  }}\n\n",
            self.legacy_method("end", def, "")
        );
    }

    /// `createXVector` and `startXVector`.
    fn vector_builder(&self, field: &FieldDef, out: &mut String) {
        let element = field.ty.vector_type();
        let size = self.idl.inline_size(&element);
        let align = self.idl.inline_alignment(&element);
        let create = self.namer.method2("create", field);
        if matches!(element.base_type, BaseType::Char | BaseType::UChar) {
            for ty in ["byte[]", "ByteBuffer"] {
                *out += &format!(
                    "  public static int {create}Vector({BUILDER}, {ty} data) {{ \
                     return builder.createByteVector(data); }}\n"
                );
            }
        } else if !self.idl.is_struct(&element) {
            let cast = if element.base_type.is_scalar() {
                source_cast(&element)
            } else {
                ""
            };
            *out += &format!(
                "  public static int {create}Vector({BUILDER}, {}[] data) {{ \
                 builder.startVector({size}, data.length, {align}); \
                 for (int i = data.length - 1; i >= 0; i--) builder.add{}({cast}data[i]); \
                 return builder.endVector(); }}\n",
                java_dest(&element),
                builder_method(false, &element)
            );
        }
        *out += &format!(
            "  public static void {}Vector({BUILDER}, int numElems) {{ \
             builder.startVector({size}, numElems, {align}); }}\n",
            self.namer.method2("start", field)
        );
    }

    // -- Keys and vectors --------------------------------------------------

    /// The order for sorting and the binary search. Unlike the code of
    /// upstream, strings and `ulong` keys are compared as unsigned, and a key
    /// that a writer left out as the default is found.
    fn key_functions(&self, def: &StructDef, key: &FieldDef, out: &mut String) {
        let class = self.namer.type_(def);
        let ty = &key.ty;
        let key_type = self.type_name_dest(ty);
        let offset = key.offset;
        let compare = |a: &str, b: &str| match ty.base_type {
            BaseType::ULong => format!("Long.compareUnsigned({a}, {b})"),
            _ => format!("{a} > {b} ? 1 : {a} < {b} ? -1 : 0"),
        };
        let (keys_compare, prepare, compare_entry) = if ty.is_string() {
            let start = |i: usize| {
                format!(
                    "    int key_{i} = __offset({offset}, o{i}, _bb);\n    \
                     key_{i} += _bb.getInt(key_{i});\n"
                )
            };
            (
                start(1)
                    + &start(2)
                    + "    return __compare_keys(_bb, key_1 + 4, _bb.getInt(key_1), _bb, \
                       key_2 + 4, _bb.getInt(key_2));\n",
                "    ByteBuffer byteKey = \
                 ByteBuffer.wrap(key.getBytes(java.nio.charset.StandardCharsets.UTF_8));\n"
                    .to_string(),
                format!(
                    "      int keyStart = __offset({offset}, bb.capacity() - tableOffset, bb);
      keyStart += bb.getInt(keyStart);
      int comp = __compare_keys(bb, keyStart + 4, bb.getInt(keyStart), byteKey, 0, byteKey.capacity());
"
                ),
            )
        } else {
            let read = |i: usize| {
                format!(
                    "    {key_type} val_{i} = {}_bb.get{}(__offset({offset}, o{i}, _bb)){};\n",
                    destination_cast(ty),
                    buffer_suffix(ty.base_type),
                    destination_mask(ty)
                )
            };
            (
                read(1) + &read(2) + &format!("    return {};\n", compare("val_1", "val_2")),
                format!("    {class} entry = new {class}();\n"),
                format!(
                    "      {key_type} val = entry.__assign(tableOffset, bb).{}();\n      \
                     int comp = {};\n",
                    self.namer.field(key),
                    compare("val", "key")
                ),
            )
        };
        *out += &format!(
            "
  @Override
  protected int keysCompare(Integer o1, Integer o2, ByteBuffer _bb) {{
{keys_compare}  }}

  public static {class} __lookup_by_key({class} obj, int vectorLocation, {key_type} key, ByteBuffer bb) {{
{prepare}    int span = bb.getInt(vectorLocation - 4);
    int start = 0;
    while (span != 0) {{
      int middle = span / 2;
      int tableOffset = __indirect(vectorLocation + 4 * (start + middle), bb);
{compare_entry}      if (comp > 0) {{
        span = middle;
      }} else if (comp < 0) {{
        middle++;
        start += middle;
        span -= middle;
      }} else {{
        return (obj == null ? new {class}() : obj).__assign(tableOffset, bb);
      }}
    }}
    return null;
  }}
"
        );
        if ty.is_string() {
            // `compareStrings` of the runtime compares signed bytes.
            *out += "
  private static int __compare_keys(ByteBuffer a, int aStart, int aLength, ByteBuffer b, int bStart, int bLength) {
    int length = Math.min(aLength, bLength);
    for (int i = 0; i < length; i++) {
      int comp = (a.get(aStart + i) & 0xFF) - (b.get(bStart + i) & 0xFF);
      if (comp != 0) return comp;
    }
    return aLength - bLength;
  }
";
        }
    }

    /// The accessor for a vector of this type.
    fn vector_class(&self, def: &StructDef, out: &mut String) {
        let class = self.namer.type_(def);
        let access = access(&def.def);
        let element = if def.fixed {
            "__element(j)"
        } else {
            "__indirect(__element(j), bb)"
        };
        *out += &format!(
            "
  {access}static final class Vector extends BaseVector {{
    public Vector __assign(int _vector, int _element_size, ByteBuffer _bb) {{ __reset(_vector, _element_size, _bb); return this; }}

    public {class} get(int j) {{ return get(new {class}(), j); }}
    public {class} get({class} obj, int j) {{  return obj.__assign({element}, bb); }}
"
        );
        let key = def.fields.iter().find(|field| field.key && !def.fixed);
        if let Some(key) = key {
            let nullable = if self.idl.opts.gen_nullable {
                "@Nullable "
            } else {
                ""
            };
            let key_type = self.type_name_dest(&key.ty);
            for (parameter, object) in [(String::new(), "null"), (format!("{class} obj, "), "obj")]
            {
                *out += &format!(
                    "    {nullable}public {class} getByKey({parameter}{key_type} key) {{  \
                     return __lookup_by_key({object}, __vector(), key, bb); }}\n"
                );
            }
        }
        *out += "  }\n";
    }
}

/// Suffix of the `add` and `put` methods of the builder.
pub(super) fn builder_method(is_struct: bool, ty: &Type) -> String {
    if ty.base_type.is_scalar() {
        capitalized(ty.base_type.java_type())
    } else if is_struct {
        "Struct".to_string()
    } else {
        "Offset".to_string()
    }
}
