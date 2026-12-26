//! The functions of the companion objects, which are mostly builders.

use super::super::kotlin_writer::{self as kotlin, function};
use super::super::model::{BaseType, FieldDef, StructDef, Type};
use super::super::writer::TemplateWriter;
use super::{cast_to_signed, key_field, lines, signed_type, single, KotlinGenerator, BUILDER};
use crate::codegen::CodeGenError;

impl KotlinGenerator<'_> {
    pub(super) fn table_functions(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        let is_static = self.is_static();
        let is_root = self.idl.root().is_some_and(|root| std::ptr::eq(root, def));
        let identifier = &self.idl.file_identifier;
        // A compile error if the runtime has another version.
        let version = "Constants.FLATBUFFERS_26_12_11()";
        self.one_line(w, "validateVersion", "", "", is_static, version);
        self.root_accessors(w, def)?;
        if is_root && !identifier.is_empty() {
            let name = self.namer.function(def) + "BufferHasIdentifier";
            let value = format!("__has_identifier(_bb, \"{identifier}\")");
            self.one_line(w, &name, "_bb: ByteBuffer", "Boolean", is_static, &value);
        }
        self.table_constructor(w, def)?;
        let start = self.legacy_method("start", def, "");
        let value = format!("builder.startTable({})", def.fields.len());
        self.one_line(w, &start, BUILDER, "", is_static, &value);
        for (position, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            self.add_function(w, field, position)?;
            if field.ty.is_vector() {
                self.vector_functions(w, field)?;
            }
        }
        self.end_function(w, def)?;
        if is_root {
            let identifier = if identifier.is_empty() {
                String::new()
            } else {
                format!(", \"{identifier}\"")
            };
            let finish = self.namer.legacy_kotlin_method("finish", def, "Buffer");
            let finish_prefixed = self.legacy_method("finishSizePrefixed", def, "Buffer");
            for (name, method) in [(finish, "finish"), (finish_prefixed, "finishSizePrefixed")] {
                let params = format!("{BUILDER}, offset: Int");
                let value = format!("builder.{method}(offset{identifier})");
                self.one_line(w, &name, &params, "", is_static, &value);
            }
        }
        if def.has_key {
            self.lookup_by_key(w, def, key_field(def)?)?;
        }
        Ok(())
    }

    fn root_accessors(&self, w: &mut TemplateWriter, def: &StructDef) -> Result<(), CodeGenError> {
        let class = self.namer.type_(def);
        let method = format!("getRootAs{class}");
        kotlin::jvm_static(w, self.is_static());
        w.add(format!(
            "fun {method}(_bb: ByteBuffer): {class} = {method}(_bb, {class}())"
        ));
        kotlin::jvm_static(w, self.is_static());
        w.add(format!(
            "fun {method}(_bb: ByteBuffer, obj: {class}): {class} {{"
        ));
        w.increment_indent();
        w.add("_bb.order(ByteOrder.LITTLE_ENDIAN)");
        w.add("return (obj.__assign(_bb.getInt(_bb.position()) + _bb.position(), _bb))");
        w.decrement_indent();
        w.add("}");
        Ok(())
    }

    /// Unlike the code of upstream, this compares strings as unsigned bytes and
    /// finds a key that a writer left out as the default.
    fn lookup_by_key(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        key: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let class = self.namer.type_(def);
        let params = format!(
            "obj: {class}?, vectorLocation: Int, key: {}, bb: ByteBuffer",
            self.type_get(def, &key.ty)
        );
        let is_static = self.is_static();
        let return_type = format!("{class}?");
        function(
            w,
            "__lookup_by_key",
            &params,
            &return_type,
            is_static,
            &|w| {
                if key.ty.is_string() {
                    w.add(
                        "val byteKey = \
                         ByteBuffer.wrap(key.toByteArray(java.nio.charset.StandardCharsets.UTF_8))",
                    );
                } else {
                    w.add(format!("val entry = {class}()"));
                }
                w.add("var span = bb.getInt(vectorLocation - 4)");
                w.add("var start = 0");
                w.add("while (span != 0) {");
                w.increment_indent();
                w.add("var middle = span / 2");
                w.add("val tableOffset = __indirect(vectorLocation + 4 * (start + middle), bb)");
                if key.ty.is_string() {
                    w.add(format!(
                        "var keyStart = __offset({}, bb.capacity() - tableOffset, bb)",
                        key.offset
                    ));
                    w.add("keyStart += bb.getInt(keyStart)");
                    w.add(
                        "val comp = __compare_keys(bb, keyStart + 4, bb.getInt(keyStart), \
                         byteKey, 0, byteKey.capacity())",
                    );
                } else {
                    w.add(format!(
                        "val value = entry.__assign(tableOffset, bb).{}",
                        self.namer.field(key)
                    ));
                    w.add("val comp = value.compareTo(key)");
                }
                let found = format!("return (obj ?: {class}()).__assign(tableOffset, bb)");
                kotlin::binary_search_step(w, &found);
                w.decrement_indent();
                w.add("}");
                w.add("return null");
                Ok(())
            },
        )?;
        if key.ty.is_string() {
            w.add("private \\");
            compare_keys(w)?;
        }
        Ok(())
    }

    // -- Tables ------------------------------------------------------------

    fn table_constructor(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        if !kotlin::has_table_constructor(self.idl, def) {
            return Ok(());
        }
        let mut params = BUILDER.to_string();
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            params += &format!(
                ", {}{}: {}{}",
                self.namer.variable(field),
                if field.is_scalar() { "" } else { "Offset" },
                field.ty.base_type.kotlin_type(),
                if field.is_scalar_optional() { "?" } else { "" }
            );
        }
        let create = self.legacy_method("create", def, "");
        function(w, &create, &params, "Int", self.is_static(), &|w| {
            kotlin::table_constructor_body(w, def, &self.namer);
            w.add(format!(
                "return {}(builder)",
                self.legacy_method("end", def, "")
            ));
            Ok(())
        })
    }

    /// The default that the builder compares with. It only has signed types,
    /// and `double` for floating point numbers.
    fn builder_default(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let base_type = field.ty.base_type;
        let default = self.default_value(field)?;
        Ok(match base_type {
            BaseType::Float => match default.strip_prefix("Float.") {
                Some(name) => format!("Double.{name}"),
                None => default.trim_end_matches('f').to_string(),
            },
            // Upstream writes the unsigned number, which no value is equal to,
            // so that the default is always written.
            BaseType::UChar | BaseType::UType => {
                wrapped(&field.constant, |bits| (bits as u8).cast_signed().into())
            }
            BaseType::UShort => wrapped(&field.constant, |bits| (bits as u16).cast_signed().into()),
            BaseType::UInt => wrapped(&field.constant, |bits| (bits as u32).cast_signed().into()),
            BaseType::ULong => match wrapped(&field.constant, u64::cast_signed).as_str() {
                "-9223372036854775808" => "Long.MIN_VALUE".to_string(),
                value => value.to_string(),
            },
            BaseType::Bool | BaseType::Double | BaseType::Long => default,
            _ => field.constant.clone(),
        })
    }

    fn add_function(
        &self,
        w: &mut TemplateWriter,
        field: &FieldDef,
        position: usize,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let name = self.namer.legacy_kotlin_method("add", field, "");
        let argument = self.namer.field(field);
        let params = format!(
            "{BUILDER}, {}: {}",
            self.namer.variable(field),
            ty.base_type.kotlin_type()
        );
        let method = self.builder_method(ty);
        let cast = if ty.base_type.is_scalar() {
            cast_to_signed(ty)
        } else {
            ""
        };
        if field.key || field.is_scalar_optional() {
            // Written even if it is the default of the builder. Upstream drops
            // an optional 0, which then reads as absent.
            let add = format!("builder.add{method}({argument}{cast})");
            let slot = format!("builder.slot({position})");
            return function(
                w,
                &name,
                &params,
                "",
                self.is_static(),
                &lines(&[&add, &slot]),
            );
        }
        let default = self.builder_default(field)?;
        let value = format!("builder.add{method}({position}, {argument}{cast}, {default})");
        self.one_line(w, &name, &params, "", self.is_static(), &value);
        Ok(())
    }

    /// Suffix of the `add` and `put` methods of the builder.
    fn builder_method(&self, ty: &Type) -> &'static str {
        if ty.base_type.is_scalar() {
            signed_type(ty.base_type)
        } else if self.idl.is_struct(ty) {
            "Struct"
        } else {
            "Offset"
        }
    }

    /// `createXVector` and `startXVector`.
    fn vector_functions(
        &self,
        w: &mut TemplateWriter,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        let size = self.idl.inline_size(&element);
        let align = self.idl.inline_alignment(&element);
        if !self.idl.is_struct(&element) {
            if element.base_type.is_unsigned() {
                w.add("@kotlin.ExperimentalUnsignedTypes");
            }
            let name = self.namer.method3("create", field, "vector");
            let params = format!("{BUILDER}, data: {}Array", element.base_type.kotlin_type());
            let add = format!(
                "    builder.add{}(data[i]{})",
                self.builder_method(&element),
                cast_to_signed(&element)
            );
            let body = [
                &format!("builder.startVector({size}, data.size, {align})"),
                "for (i in data.size - 1 downTo 0) {",
                &add,
                "}",
                "return builder.endVector()",
            ];
            function(w, &name, &params, "Int", self.is_static(), &lines(&body))?;
        }
        let name = self.namer.method3("start", field, "Vector");
        let params = format!("{BUILDER}, numElems: Int");
        let value = format!("builder.startVector({size}, numElems, {align})");
        self.one_line(w, &name, &params, "", self.is_static(), &value);
        Ok(())
    }

    fn end_function(&self, w: &mut TemplateWriter, def: &StructDef) -> Result<(), CodeGenError> {
        let name = self.legacy_method("end", def, "");
        function(w, &name, BUILDER, "Int", self.is_static(), &|w| {
            w.add("val o = builder.endTable()");
            w.increment_indent();
            for field in &def.fields {
                if !field.deprecated && field.is_required() {
                    w.add(format!("builder.required(o, {})", field.offset));
                }
            }
            w.decrement_indent();
            w.add("return o");
            Ok(())
        })
    }

    // -- Structs -----------------------------------------------------------

    pub(super) fn struct_constructor(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        let mut params = BUILDER.to_string();
        self.struct_params(def, "", 0, &mut params);
        if ["UByteArray", "UShortArray", "UIntArray", "ULongArray"]
            .iter()
            .any(|ty| params.contains(ty))
        {
            w.add("@kotlin.ExperimentalUnsignedTypes");
        }
        let create = self.legacy_method("create", def, "");
        function(w, &create, &params, "Int", self.is_static(), &|w| {
            self.struct_body(w, def, "", 0);
            w.add("return builder.offset()");
            Ok(())
        })
    }

    /// Parameters for all fields, including those of nested structs. `arrays`
    /// counts the enclosing arrays.
    fn struct_params(&self, def: &StructDef, prefix: &str, arrays: usize, out: &mut String) {
        for field in &def.fields {
            let arrays = arrays + usize::from(field.ty.is_array());
            let name = format!("{prefix}{}", self.namer.variable(field));
            if let Some(nested) = self.idl.type_struct(&field.ty) {
                self.struct_params(nested, &format!("{name}_"), arrays, out);
                continue;
            }
            let ty = single(&field.ty).base_type.kotlin_type();
            let ty = match arrays {
                0 => ty.to_string(),
                _ => (1..arrays).fold(format!("{ty}Array"), |inner, _| format!("Array<{inner}>")),
            };
            *out += &format!(", {name}: {ty}");
        }
    }

    /// Write the struct back to front, with explicit padding.
    fn struct_body(&self, w: &mut TemplateWriter, def: &StructDef, prefix: &str, arrays: usize) {
        w.add(format!("builder.prep({}, {})", def.minalign, def.bytesize));
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                w.add(format!("builder.pad({})", field.padding));
            }
            let name = format!("{prefix}{}", self.namer.variable(field));
            let is_array = field.ty.is_array();
            let inner = arrays + usize::from(is_array);
            if is_array {
                w.add(format!(
                    "for (_idx{arrays} in {} - 1 downTo 0) {{",
                    field.ty.fixed_length
                ));
                w.increment_indent();
            }
            if let Some(nested) = self.idl.type_struct(&field.ty) {
                self.struct_body(w, nested, &format!("{name}_"), inner);
            } else {
                let ty = single(&field.ty);
                let index: String = (0..inner).map(|i| format!("[_idx{i}]")).collect();
                w.add(format!(
                    "builder.put{}({name}{index}{})",
                    self.builder_method(&ty),
                    cast_to_signed(&ty)
                ));
            }
            if is_array {
                w.decrement_indent();
                w.add("}");
            }
        }
    }
}

/// The order of strings; `compareStrings` of the runtime compares signed bytes.
fn compare_keys(w: &mut TemplateWriter) -> Result<(), CodeGenError> {
    let params = "a: ByteBuffer, aStart: Int, aLength: Int, \
                  b: ByteBuffer, bStart: Int, bLength: Int";
    let body = [
        "for (i in 0 until minOf(aLength, bLength)) {",
        "    val comp = a.get(aStart + i).toUByte().compareTo(b.get(bStart + i).toUByte())",
        "    if (comp != 0) return comp",
        "}",
        "return aLength - bLength",
    ];
    let write_body = lines(&body);
    function(w, "__compare_keys", params, "Int", false, &write_body)
}

/// `constant`, or the signed number with the same bits if it is too large.
fn wrapped(constant: &str, signed: impl Fn(u64) -> i64) -> String {
    match constant.parse() {
        Ok(bits) => signed(bits).to_string(),
        Err(_) => constant.to_string(),
    }
}
