//! Kotlin Multiplatform generator, a port of upstream's
//! `idl_gen_kotlin_kmp.cpp` (Apache-2.0).

use super::base::{file, GENERATED_WARNING};
use super::kotlin_writer::{
    self as kotlin, companion_object, function, getter_one_line, jvm_static, literal_suffix,
};
use super::model::{BaseType, Definition, EnumDef, FieldDef, Idl, StructDef, Type};
use super::namer::{Escape, IdlNamer, NamerConfig};
use super::text::Case;
use super::writer::TemplateWriter;
use crate::codegen::{CodeGenError, GeneratedFile};

const BUILDER: &str = "builder: FlatBufferBuilder";

pub(super) fn generate(idl: &Idl<'_>) -> Result<Vec<GeneratedFile>, CodeGenError> {
    let generator = Generator {
        idl,
        namer: IdlNamer::new(namer_config(idl), kotlin::KEYWORDS),
    };
    let mut files = Vec::new();
    let mut one_file = String::new();
    let mut save = |def: &Definition, code: String| {
        if idl.opts.one_file {
            one_file.push_str(&code);
        } else {
            let name = generator.namer.escape_keyword(&def.name);
            files.push(generator.source_file(&name, &def.namespace, &code));
        }
    };
    // Like upstream, write a file without a class for the types of included
    // files.
    for def in &idl.enums {
        let mut w = TemplateWriter::new("    ");
        if !def.def.generated {
            generator.gen_enum(&mut w, def)?;
        }
        w.add("");
        if !def.def.generated {
            w.add(format!(
                "typealias {}Array = {}Array",
                generator.namer.type_(def),
                type_basic(def.underlying_type.base_type)
            ));
        }
        save(&def.def, w.finish()?);
    }
    for def in &idl.structs {
        let mut w = TemplateWriter::new("    ");
        if !def.def.generated {
            generator.gen_struct(&mut w, def)?;
        }
        w.add("");
        if !def.def.generated {
            generator.gen_offset_alias(&mut w, def);
        }
        save(&def.def, w.finish()?);
    }
    if idl.opts.one_file && !one_file.is_empty() {
        files.push(generator.source_file(idl.file_name, &idl.current_namespace, &one_file));
    }
    Ok(files)
}

fn namer_config(idl: &Idl<'_>) -> NamerConfig {
    NamerConfig {
        types: Case::Keep,
        constants: Case::UpperCamel,
        methods: Case::LowerCamel,
        functions: Case::Keep,
        fields: Case::LowerCamel,
        variables: Case::LowerCamel,
        variants: Case::UpperCamel,
        enum_variant_seperator: "",
        escape_keywords: Escape::AfterConvertingCase,
        namespaces: Case::LowerCamel,
        namespace_seperator: ".",
        object_prefix: String::new(),
        object_suffix: "T".to_string(),
        keyword_prefix: "",
        keyword_suffix: "E",
        filenames: Case::UpperCamel,
        directories: Case::LowerCamel,
        filename_suffix: String::new(),
        filename_extension: ".kt".to_string(),
    }
    .with_flag_options(idl.opts)
}

struct Generator<'a> {
    idl: &'a Idl<'a>,
    namer: IdlNamer,
}

impl Generator<'_> {
    fn source_file(&self, name: &str, namespace: &[String], code: &str) -> GeneratedFile {
        let mut out = format!("// {GENERATED_WARNING}\n\n");
        let package = self.namer.namespace(namespace);
        if !package.is_empty() {
            out.push_str(&format!("package {package}\n\n"));
        }
        out.push_str("import com.google.flatbuffers.kotlin.*\n");
        out.push_str("import kotlin.jvm.JvmInline\n");
        out.push_str(code);
        let path = format!(
            "{}{}{}",
            self.namer.directories_from(namespace, Case::Snake),
            self.namer.file_stem(name),
            self.namer.config.filename_extension
        );
        file(path, out)
    }

    // -- Types -------------------------------------------------------------

    fn is_static(&self) -> bool {
        self.idl.opts.gen_jvmstatic
    }

    fn struct_of(&self, ty: &Type) -> Result<&StructDef, CodeGenError> {
        self.idl
            .type_struct(ty)
            .ok_or_else(|| CodeGenError::Internal("type without a table or struct".to_string()))
    }

    fn in_namespace(&self, namespace: &[String], name: &str) -> String {
        let namespace = self.namer.namespace(namespace);
        if namespace.is_empty() {
            name.to_string()
        } else {
            format!("{namespace}.{name}")
        }
    }

    fn definition_type(&self, def: &Definition) -> String {
        self.in_namespace(&def.namespace, &def.name)
    }

    fn struct_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        Ok(self.definition_type(&self.struct_of(ty)?.def))
    }

    /// The class of an enum or a union discriminator.
    fn enum_type(&self, ty: &Type) -> Option<String> {
        self.idl
            .type_enum(ty)
            .filter(|_| ty.is_enum())
            .map(|def| self.in_namespace(&def.def.namespace, &self.namer.type_(def)))
    }

    /// The type of an array parameter with elements of type `ty`.
    fn array_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        if let Some(name) = self.enum_type(ty) {
            return Ok(name + "Array");
        }
        Ok(match ty.base_type {
            base_type if base_type.is_scalar() => format!("{}Array", type_basic(base_type)),
            BaseType::Struct => self.struct_type(ty)? + "OffsetArray",
            BaseType::Union => "UnionOffsetArray".to_string(),
            BaseType::String => "StringOffsetArray".to_string(),
            _ => format!("{}OffsetArray", type_basic(ty.element)),
        })
    }

    /// The type of a value given to the builder.
    fn gen_type(&self, ty: &Type) -> Result<String, CodeGenError> {
        if let Some(name) = self.enum_type(ty) {
            return Ok(name);
        }
        let base_type = type_basic(ty.base_type);
        Ok(match ty.base_type {
            BaseType::Array | BaseType::Vector => match ty.element {
                BaseType::Struct => format!("{base_type}<{}>", self.struct_type(ty)?),
                BaseType::String => format!("{base_type}<String>"),
                element => format!("{base_type}<{}>", type_basic(element)),
            },
            BaseType::Struct => format!("{base_type}<{}>", self.struct_type(ty)?),
            BaseType::String => format!("{base_type}<String>"),
            _ => base_type.to_string(),
        })
    }

    /// The type of a value read from a buffer.
    fn type_get(&self, ty: &Type) -> Result<String, CodeGenError> {
        match ty.base_type {
            base_type if base_type.is_scalar() => self.gen_type(ty),
            BaseType::String => Ok("String".to_string()),
            BaseType::Vector => self.type_get(&ty.vector_type()),
            BaseType::Struct => self.struct_type(ty),
            _ => Ok("Table".to_string()),
        }
    }

    fn getter_return_type(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        let ty = &field.ty;
        let nullable = field.is_scalar_optional()
            || matches!(
                ty.base_type,
                BaseType::String | BaseType::Struct | BaseType::Union
            )
            || (ty.base_type == BaseType::Vector && !ty.element.is_scalar());
        Ok(self.type_get(ty)? + if nullable { "?" } else { "" })
    }

    // -- Defaults ----------------------------------------------------------

    /// `null`, float and bool defaults.
    fn simple_default(&self, field: &FieldDef) -> Result<Option<String>, CodeGenError> {
        let base_type = field.ty.base_type;
        Ok(if field.is_scalar_optional() {
            Some("null".to_string())
        } else if base_type.is_float() {
            Some(kotlin::FLOATS.generate(field)?)
        } else if base_type.is_bool() {
            Some((field.constant != "0").to_string())
        } else {
            None
        })
    }

    /// The default that the builder compares with.
    fn buffer_default(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        Ok(match self.simple_default(field)? {
            Some(text) => text,
            None => format!("{}{}", field.constant, literal_suffix(field.ty.base_type)),
        })
    }

    /// The default that getters return.
    fn getter_default(&self, field: &FieldDef) -> Result<String, CodeGenError> {
        if let Some(text) = self.simple_default(field)? {
            return Ok(text);
        }
        let ty = &field.ty;
        let single = if ty.is_vector() {
            ty.vector_type()
        } else {
            *ty
        };
        let value = format!("{}{}", field.constant, literal_suffix(single.base_type));
        if single.is_enum() {
            return Ok(self.wrap_enum(ty, &value));
        }
        if !ty.is_vector() {
            return Ok(value);
        }
        Ok(match ty.element {
            BaseType::Union | BaseType::Struct | BaseType::String => "null".to_string(),
            BaseType::Bool => (field.constant != "0").to_string(),
            BaseType::Float => format!("{}f", field.constant),
            BaseType::Double => format!("{}.toDouble()", field.constant),
            _ => value,
        })
    }

    /// `value` as an instance of the enum of `ty` or its elements, if any.
    fn wrap_enum(&self, ty: &Type, value: &str) -> String {
        let single = if ty.is_vector() {
            ty.vector_type()
        } else {
            *ty
        };
        match self.enum_type(&single) {
            Some(name) => format!("{name}({value})"),
            None => value.to_string(),
        }
    }

    // -- Enums -------------------------------------------------------------

    fn gen_enum(&self, w: &mut TemplateWriter, def: &EnumDef) -> Result<(), CodeGenError> {
        kotlin::comment(w, &def.def.doc_comment);
        let enum_type = self.namer.type_(def);
        let base_type = def.underlying_type.base_type;
        w.add("@Suppress(\"unused\")");
        w.add("@JvmInline");
        w.add(format!(
            "value class {enum_type} (val value: {}) {{",
            type_basic(base_type)
        ));
        w.increment_indent();
        companion_object(w, &|w| {
            for val in &def.vals {
                w.set("name", self.namer.variant(val));
                w.set("type", enum_type.as_str());
                let suffix = literal_suffix(base_type);
                w.set("val", format!("{}{suffix}", def.value_text(val)));
                kotlin::comment(w, &val.doc_comment);
                w.add("val {{name}} = {{type}}({{val}})");
            }
            if kotlin::has_name_table(def) {
                let table = kotlin::name_table(def);
                kotlin::property_one_line(w, "names", "Array<String>", &table);
                let first = def
                    .min_value()
                    .filter(|val| val.is_non_zero())
                    .map(|val| format!(" - {}.value.toInt()", self.namer.variant(val)))
                    .unwrap_or_default();
                self.one_line(
                    w,
                    "name",
                    &format!("e: {enum_type}"),
                    "String",
                    self.is_static(),
                    &format!("names[e.value.toInt(){first}]"),
                );
            }
            Ok(())
        })?;
        w.decrement_indent();
        w.add("}");
        Ok(())
    }

    // -- Tables and structs ------------------------------------------------

    /// `fun name(params) : return_type = value`
    fn one_line(
        &self,
        w: &mut TemplateWriter,
        name: &str,
        params: &str,
        return_type: &str,
        is_static: bool,
        value: &str,
    ) {
        jvm_static(w, is_static);
        let return_type = if return_type.is_empty() {
            String::new()
        } else {
            format!(" : {return_type}")
        };
        w.add(format!("fun {name}({params}){return_type} = \\"));
        w.add(value);
    }

    /// A type alias for arrays of offsets, which avoids boxing them.
    fn gen_offset_alias(&self, w: &mut TemplateWriter, def: &StructDef) {
        let name = self.namer.type_(def);
        w.add(format!("typealias {name}OffsetArray = OffsetArray<{name}>"));
        w.add("");
        w.add(format!(
            "inline fun {name}OffsetArray(size: Int, crossinline call: (Int) -> Offset<{name}>): \
             {name}OffsetArray ="
        ));
        w.increment_indent();
        w.add(format!(
            "{name}OffsetArray(IntArray(size) {{ call(it).value }})"
        ));
    }

    fn gen_struct(&self, w: &mut TemplateWriter, def: &StructDef) -> Result<(), CodeGenError> {
        kotlin::comment(w, &def.def.doc_comment);
        w.set("struct_name", self.namer.type_(def));
        w.set("superclass", if def.fixed { "Struct" } else { "Table" });
        w.add("@Suppress(\"unused\")");
        w.add("class {{struct_name}} : {{superclass}}() {\n");
        w.increment_indent();
        self.one_line(
            w,
            "init",
            "i: Int, buffer: ReadWriteBuffer",
            &self.namer.type_(def),
            false,
            "reset(i, buffer)",
        );
        w.add("");
        for field in def.fields.iter().filter(|field| !field.deprecated) {
            self.field_accessors(w, def, field)?;
            w.add("");
        }
        if def.has_key && !def.fixed {
            self.keys_compare(w, key_field(def)?)?;
        }
        companion_object(w, &|w| {
            if def.fixed {
                w.add("");
                self.struct_constructor(w, def)
            } else {
                self.table_functions(w, def)
            }
        })?;
        w.decrement_indent();
        w.add("}");
        Ok(())
    }

    fn field_accessors(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        field: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let ty = &field.ty;
        let offset = field.offset;
        let name = self.namer.field(field);
        let field_type = self.type_get(ty)?;
        let return_type = self.getter_return_type(field)?;
        let read = self.buffer_getter(ty, "bb");
        kotlin::comment(w, &field.def.doc_comment);
        w.set("offset", offset.to_string());
        w.set("return_type", return_type.as_str());
        w.set("field_type", field_type.as_str());
        w.set("field_name", name.as_str());
        w.set("field_default", self.getter_default(field)?);
        w.set("bbgetter", read.as_str());

        let new_object = format!("{name}({field_type}()");
        let object_param = format!("obj: {field_type}");
        match ty.base_type {
            base_type if base_type.is_scalar() => {
                let value = if def.fixed {
                    self.wrap_enum(ty, "{{bbgetter}}(bufferPos + {{offset}})")
                } else {
                    let found = self.wrap_enum(ty, "{{bbgetter}}(it + bufferPos)");
                    lookup_field(offset, &found, "{{field_default}}")
                };
                getter_one_line(w, &name, &return_type, &value);
            }
            BaseType::Struct => {
                getter_one_line(w, &name, &return_type, &format!("{new_object})"));
                let value = if def.fixed {
                    "obj.init(bufferPos + {{offset}}, bb)".to_string()
                } else {
                    let position = self.indirect(ty, "it + bufferPos")?;
                    lookup_field(offset, &format!("obj.init({position}, bb)"), "null")
                };
                self.one_line(w, &name, &object_param, &return_type, false, &value);
            }
            BaseType::String => {
                let value = lookup_field(offset, "string(it + bufferPos)", "null");
                getter_one_line(w, &name, &return_type, &value);
            }
            BaseType::Vector => self.vector_accessors(w, field, &name, &return_type)?,
            BaseType::Union => {
                let value = lookup_field(offset, &format!("{read}(obj, it + bufferPos)"), "null");
                self.one_line(w, &name, &object_param, &return_type, false, &value);
            }
            _ => {
                return Err(CodeGenError::Internal(format!(
                    "field '{}' has a type without an accessor",
                    field.name()
                )))
            }
        }

        let element_size = match ty.base_type {
            BaseType::String => Some(1),
            BaseType::Vector if ty.element.is_scalar() => {
                Some(self.idl.inline_size(&ty.vector_type()))
            }
            _ => None,
        };
        if let Some(size) = element_size {
            self.one_line(
                w,
                &format!("{name}AsBuffer"),
                "",
                "ReadBuffer",
                false,
                &format!("vectorAsBuffer(bb, {offset}, {size})"),
            );
        }

        if let Some(nested) = field.nested_flatbuffer {
            let nested = &self.idl.struct_def(nested).def;
            let nested_type = self.definition_type(nested);
            let method = format!("{name}As{}", nested.name);
            let return_type = format!("{nested_type}?");
            getter_one_line(
                w,
                &method,
                &return_type,
                &format!("{method}({nested_type}())"),
            );
            self.one_line(
                w,
                &method,
                &format!("obj: {nested_type}"),
                &return_type,
                false,
                &lookup_field(offset, "obj.init(indirect(vector(it)), bb)", "null"),
            );
        }
        Ok(())
    }

    fn vector_accessors(
        &self,
        w: &mut TemplateWriter,
        field: &FieldDef,
        name: &str,
        return_type: &str,
    ) -> Result<(), CodeGenError> {
        let element = field.ty.vector_type();
        let offset = field.offset;
        let field_type = self.type_get(&field.ty)?;
        let index = format!("vector(it) + j * {}", self.idl.inline_size(&element));
        if element.base_type == BaseType::Struct {
            let value = format!("{name}({field_type}(), j)");
            self.one_line(w, name, "j: Int", return_type, false, &value);
        }
        let params = match element.base_type {
            BaseType::Struct | BaseType::Union => format!("obj: {field_type}, j: Int"),
            _ => "j: Int".to_string(),
        };
        let read = self.buffer_getter(&element, "bb");
        let found = match element.base_type {
            BaseType::Struct => format!("obj.init({}, bb)", self.indirect(&element, &index)?),
            BaseType::Union => format!("{read}(obj, {index})"),
            _ if element.is_enum() => format!("{field_type}({read}({index}))"),
            _ => format!("{read}({index})"),
        };
        let value = lookup_field(offset, &found, &self.getter_default(field)?);
        self.one_line(w, name, &params, return_type, false, &value);
        let value = lookup_field(offset, "vectorLength(it)", "0");
        getter_one_line(w, &format!("{name}Length"), "Int", &value);

        if !self.idl.is_table(&element) {
            return Ok(());
        }
        let table = self.struct_of(&element)?;
        if let Some(key) = table.fields.iter().find(|field| field.key) {
            let table_type = self.definition_type(&table.def);
            let method = self.namer.method2(field, "ByKey");
            let key_param = format!("key: {}", self.type_get(&key.ty)?);
            let obj_param = format!("obj: {table_type}, {key_param}");
            for (params, obj) in [(key_param, "null"), (obj_param, "obj")] {
                let found = format!("{table_type}.lookupByKey({obj}, vector(it), key, bb)");
                let value = lookup_field(offset, &found, "null");
                let return_type = format!("{table_type}?");
                self.one_line(w, &method, &params, &return_type, false, &value);
            }
        }
        Ok(())
    }

    /// The function that reads a value of type `ty`.
    fn buffer_getter(&self, ty: &Type, buffer: &str) -> String {
        match ty.base_type {
            BaseType::String => "string".to_string(),
            BaseType::Struct => "__struct".to_string(),
            BaseType::Union => "union".to_string(),
            BaseType::Vector => self.buffer_getter(&ty.vector_type(), buffer),
            BaseType::UType | BaseType::UChar => format!("{buffer}.getUByte"),
            BaseType::Char | BaseType::None => format!("{buffer}.get"),
            BaseType::Bool => format!("0.toByte() != {buffer}.get"),
            base_type => format!("{buffer}.get{}", type_basic(base_type)),
        }
    }

    fn indirect(&self, ty: &Type, index: &str) -> Result<String, CodeGenError> {
        Ok(if self.struct_of(ty)?.fixed {
            index.to_string()
        } else {
            format!("indirect({index})")
        })
    }

    // -- Keys --------------------------------------------------------------

    fn keys_compare(&self, w: &mut TemplateWriter, key: &FieldDef) -> Result<(), CodeGenError> {
        let offset = key.offset;
        w.add("override \\");
        function(
            w,
            "keysCompare",
            "o1: Offset<*>, o2: Offset<*>, buffer: ReadWriteBuffer",
            "Int",
            false,
            &|w| {
                if key.ty.is_string() {
                    w.add(format!(
                        " return compareStrings(offset({offset}, o1, buffer), \
                         offset({offset}, o2, buffer), buffer)"
                    ));
                } else {
                    let read = self.buffer_getter(&key.ty, "buffer");
                    w.add(format!("val a = {read}(offset({offset}, o1, buffer))"));
                    w.add(format!("val b = {read}(offset({offset}, o2, buffer))"));
                    w.add("return (a - b).toInt().sign()");
                }
                Ok(())
            },
        )
    }

    fn lookup_by_key(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        key: &FieldDef,
    ) -> Result<(), CodeGenError> {
        let class = self.namer.type_(def);
        let position = format!(
            "offset({}, (bb.capacity - tableOffset).toOffset<Int>(), bb)",
            key.offset
        );
        let params = format!(
            "obj: {class}?, vectorLocation: Int, key: {}, bb: ReadWriteBuffer",
            self.type_get(&key.ty)?
        );
        let return_type = format!("{class}?");
        function(
            w,
            "lookupByKey",
            &params,
            &return_type,
            self.is_static(),
            &|w| {
                if key.ty.is_string() {
                    w.add("val byteKey = key.encodeToByteArray()");
                }
                w.add("var span = bb.getInt(vectorLocation - 4)");
                w.add("var start = 0");
                w.add("while (span != 0) {");
                w.increment_indent();
                w.add("var middle = span / 2");
                w.add("val tableOffset = indirect(vectorLocation + 4 * (start + middle), bb)");
                if key.ty.is_string() {
                    w.add(format!(
                        "val comp = compareStrings({position}, byteKey, bb)"
                    ));
                } else {
                    let read = self.buffer_getter(&key.ty, "bb");
                    w.add(format!("val value = {read}({position})"));
                    w.add("val comp = value.compareTo(key)");
                }
                kotlin::binary_search_step(
                    w,
                    &format!("return (obj ?: {class}()).init(tableOffset, bb)"),
                );
                w.decrement_indent();
                w.add("}");
                w.add("return null");
                Ok(())
            },
        )
    }

    // -- Builders ----------------------------------------------------------

    fn table_functions(&self, w: &mut TemplateWriter, def: &StructDef) -> Result<(), CodeGenError> {
        let is_static = self.is_static();
        let class = self.namer.type_(def);
        let is_root = self.idl.root().is_some_and(|root| std::ptr::eq(root, def));
        let identifier = &self.idl.file_identifier;
        self.one_line(w, "validateVersion", "", "", is_static, "VERSION_2_0_8");

        w.add("");
        // Upstream writes the annotation twice.
        jvm_static(w, is_static);
        self.one_line(
            w,
            "asRoot",
            "buffer: ReadWriteBuffer",
            &class,
            false,
            &format!("asRoot(buffer, {class}())"),
        );
        jvm_static(w, is_static);
        self.one_line(
            w,
            "asRoot",
            &format!("buffer: ReadWriteBuffer, obj: {class}"),
            &class,
            false,
            "obj.init(buffer.getInt(buffer.limit) + buffer.limit, buffer)",
        );

        w.add("");
        if is_root && !identifier.is_empty() {
            self.one_line(
                w,
                &format!("{}BufferHasIdentifier", self.namer.function(def)),
                "buffer: ReadWriteBuffer",
                "Boolean",
                is_static,
                &format!("hasIdentifier(buffer, \"{identifier}\")"),
            );
        }

        w.add("");
        self.table_constructor(w, def)?;
        self.one_line(
            w,
            &format!("start{}", def.name()),
            BUILDER,
            "",
            is_static,
            &format!("builder.startTable({})", def.fields.len()),
        );
        for (position, field) in def.fields.iter().enumerate() {
            if field.deprecated {
                continue;
            }
            w.add("");
            self.add_function(w, field, position)?;
            if field.ty.is_vector() {
                self.vector_functions(w, field)?;
            }
        }

        w.add("");
        self.end_function(w, def)?;
        if is_root {
            let identifier = if identifier.is_empty() {
                String::new()
            } else {
                format!(", \"{identifier}\"")
            };
            let params = format!("{BUILDER}, offset: Offset<{class}>");
            let finish = self.namer.legacy_kotlin_method("finish", def, "Buffer");
            let finish_prefixed = format!("finishSizePrefixed{}Buffer", def.name());
            for (name, method) in [(finish, "finish"), (finish_prefixed, "finishSizePrefixed")] {
                w.add("");
                let value = format!("builder.{method}(offset{identifier})");
                self.one_line(w, &name, &params, "", is_static, &value);
            }
        }
        if def.has_key {
            w.add("");
            self.lookup_by_key(w, def, key_field(def)?)?;
        }
        Ok(())
    }

    /// `createX`, for tables without inline structs.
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
            params.push_str(&format!(
                ", {}{}: {}{}",
                self.namer.variable(field),
                if field.is_scalar() { "" } else { "Offset" },
                self.gen_type(&field.ty)?,
                if field.is_scalar_optional() { "?" } else { "" }
            ));
        }
        function(
            w,
            &format!("create{}", def.name()),
            &params,
            &format!("Offset<{}>", self.namer.type_(def)),
            self.is_static(),
            &|w| {
                kotlin::table_constructor_body(w, def, &self.namer);
                w.add(format!(
                    "return {}(builder)",
                    self.namer.method2("end", def)
                ));
                Ok(())
            },
        )
    }

    fn add_function(
        &self,
        w: &mut TemplateWriter,
        field: &FieldDef,
        position: usize,
    ) -> Result<(), CodeGenError> {
        let name = self.namer.legacy_kotlin_method("add", field, "");
        let argument = self.namer.field(field);
        let params = format!(
            "{BUILDER}, {}: {}",
            self.namer.variable(field),
            self.gen_type(&field.ty)?
        );
        let is_struct = self.idl.is_struct(&field.ty);
        let method = if is_struct { "Struct" } else { "" };
        if field.key {
            return function(w, &name, &params, "", self.is_static(), &|w| {
                // A key is always written, even if it has the default value.
                w.add(format!("builder.add{method}({argument})"));
                w.add(format!("builder.slot({position})"));
                Ok(())
            });
        }
        let value = if field.ty.is_enum() || is_struct {
            ".value"
        } else {
            ""
        };
        let default = self.buffer_default(field)?;
        self.one_line(
            w,
            &name,
            &params,
            "",
            self.is_static(),
            &format!("builder.add{method}({position}, {argument}{value}, {default})"),
        );
        Ok(())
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
            w.add("");
            function(
                w,
                &self.namer.method3("create", field, "vector"),
                &format!("{BUILDER}, vector:{}", self.array_type(&element)?),
                &self.gen_type(&field.ty)?,
                self.is_static(),
                &|w| {
                    w.add(format!("builder.startVector({size}, vector.size, {align})"));
                    w.add("for (i in vector.size - 1 downTo 0) {");
                    w.increment_indent();
                    w.add("builder.add(vector[i])");
                    w.decrement_indent();
                    w.add("}");
                    w.add("return builder.endVector()");
                    Ok(())
                },
            )?;
        }
        w.add("");
        self.one_line(
            w,
            &self.namer.method3("start", field, "Vector"),
            &format!("{BUILDER}, numElems: Int"),
            "",
            self.is_static(),
            &format!("builder.startVector({size}, numElems, {align})"),
        );
        Ok(())
    }

    fn end_function(&self, w: &mut TemplateWriter, def: &StructDef) -> Result<(), CodeGenError> {
        let return_type = format!("Offset<{}>", self.namer.type_(def));
        function(
            w,
            &self.namer.method2("end", def),
            BUILDER,
            &return_type,
            self.is_static(),
            &|w| {
                w.add(format!("val o: {return_type} = builder.endTable()"));
                w.increment_indent();
                for field in def.fields.iter() {
                    if !field.deprecated && field.is_required() {
                        w.add(format!(
                            "builder.required(o, {}, \"{}\")",
                            field.offset,
                            field.name()
                        ));
                    }
                }
                w.decrement_indent();
                w.add("return o");
                Ok(())
            },
        )
    }

    fn struct_constructor(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
    ) -> Result<(), CodeGenError> {
        let mut params = BUILDER.to_string();
        self.struct_params(def, "", &mut params)?;
        function(
            w,
            &format!("create{}", def.name()),
            &params,
            &format!("Offset<{}>", self.namer.type_(def)),
            self.is_static(),
            &|w| {
                self.struct_body(w, def, "")?;
                w.add("return Offset(builder.offset())");
                Ok(())
            },
        )
    }

    /// Parameters for all fields, including those of nested structs.
    fn struct_params(
        &self,
        def: &StructDef,
        prefix: &str,
        out: &mut String,
    ) -> Result<(), CodeGenError> {
        for field in &def.fields {
            let name = format!("{prefix}{}", self.namer.variable(field));
            if self.idl.is_struct(&field.ty) {
                self.struct_params(self.struct_of(&field.ty)?, &format!("{name}_"), out)?;
            } else {
                out.push_str(&format!(", {name}: {}", self.gen_type(&field.ty)?));
            }
        }
        Ok(())
    }

    /// Write the struct back to front, with explicit padding.
    fn struct_body(
        &self,
        w: &mut TemplateWriter,
        def: &StructDef,
        prefix: &str,
    ) -> Result<(), CodeGenError> {
        w.add(format!("builder.prep({}, {})", def.minalign, def.bytesize));
        for field in def.fields.iter().rev() {
            if field.padding != 0 {
                w.add(format!("builder.pad({})", field.padding));
            }
            if self.idl.is_struct(&field.ty) {
                // Not the name of the parameter if the case differs.
                let prefix = format!("{prefix}{}_", field.name());
                self.struct_body(w, self.struct_of(&field.ty)?, &prefix)?;
            } else {
                let value = if field.ty.is_enum() { ".value" } else { "" };
                w.add(format!(
                    "builder.put({prefix}{}{value})",
                    self.namer.variable(field)
                ));
            }
        }
        Ok(())
    }
}

fn key_field(def: &StructDef) -> Result<&FieldDef, CodeGenError> {
    def.fields
        .iter()
        .rfind(|field| field.key && !field.deprecated)
        .ok_or_else(|| super::base::unsupported(&def.def, "its key field is deprecated"))
}

fn lookup_field(offset: usize, found: &str, absent: &str) -> String {
    format!("lookupField({offset}, {absent} ) {{ {found} }}")
}

fn type_basic(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::None | BaseType::UType | BaseType::UChar => "UByte",
        BaseType::Bool => "Boolean",
        BaseType::Char => "Byte",
        BaseType::Short => "Short",
        BaseType::UShort => "UShort",
        BaseType::Int => "Int",
        BaseType::UInt => "UInt",
        BaseType::Long => "Long",
        BaseType::ULong => "ULong",
        BaseType::Float => "Float",
        BaseType::Double => "Double",
        BaseType::String | BaseType::Struct => "Offset",
        BaseType::Union => "UnionOffset",
        BaseType::Vector | BaseType::Vector64 | BaseType::Array => "VectorOffset",
    }
}
