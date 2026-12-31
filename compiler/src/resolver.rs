//! What the names and values in a schema stand for: a port of the checks in
//! upstream's `idl_parser.cpp` (Apache-2.0).
//!
//! Upstream reads and checks at the same time, so what a declaration may use
//! depends on those in front of it. An enum has to be declared before its use,
//! for example. A table does not: the first use of an unknown name declares it
//! in advance, and it has to be defined at the end. So this goes through the
//! declarations in their order, with the same tables of names.

use std::collections::{HashMap, HashSet};

use crate::bfbs_writer::BUILTIN_ATTRIBUTES;
use crate::error::{AnalyzeError, Result};
use crate::idl_number::{call, float_of, integer_of, is_float, limits, type_name};
use crate::parser::{Declaration, ParserState, RootType};
use crate::schema::{
    unquoted, Attributes, BaseType, DefaultKind, DefaultValue, Enum, EnumVal, Field, KeyValue,
    Namespace, Object, Schema, Span, Type,
};

/// Upstream's `FLATBUFFERS_MAX_ALIGNMENT`.
const MAX_ALIGNMENT: u32 = 32;

/// Replace the names and unchecked values in `schema` by what they stand for.
pub(crate) fn resolve(schema: &mut Schema, state: &ParserState) -> Result<()> {
    let mut resolver = Resolver {
        schema,
        structs: Vec::new(),
        struct_names: HashMap::new(),
        enum_names: HashMap::new(),
        types: HashSet::new(),
        services: HashSet::new(),
        attributes: BUILTIN_ATTRIBUTES.map(str::to_string).into(),
        root: None,
    };
    for declaration in &state.declarations {
        match declaration {
            Declaration::Attribute(name) => {
                resolver.attributes.insert(name.clone());
                if !resolver.schema.declared_attributes.contains(name) {
                    resolver.schema.declared_attributes.push(name.clone());
                }
            }
            Declaration::Object(index) => resolver.object(*index)?,
            Declaration::Enum(index) => resolver.enumeration(*index)?,
            Declaration::Service(index) => resolver.service(*index)?,
            Declaration::RootType(root_type) => resolver.root_type(root_type)?,
            Declaration::EndOfInclude => resolver.root = None,
        }
    }
    resolver.finish()
}

fn invalid(message: impl Into<String>, span: Option<&Span>) -> AnalyzeError {
    AnalyzeError::Invalid {
        message: message.into(),
        span: span.cloned(),
    }
}

/// The constant of an attribute, which is 0 if it has no value.
fn constant<'a>(attributes: Option<&'a Attributes>, name: &str) -> Option<&'a str> {
    let mut entries = attributes?.entries.iter();
    let entry = entries.find(|entry| entry.key.as_deref() == Some(name))?;
    Some(entry.value.as_deref().map_or("0", unquoted))
}

fn text(name: &Option<String>) -> &str {
    name.as_deref().unwrap_or_default()
}

fn namespace_of(namespace: &Option<Namespace>) -> String {
    let name = namespace.as_ref().and_then(|n| n.namespace.clone());
    name.unwrap_or_default()
}

/// `name` in `namespace`.
fn qualified(namespace: &str, name: &str) -> String {
    if namespace.is_empty() {
        name.to_string()
    } else {
        format!("{namespace}.{name}")
    }
}

/// Look for `name` in `namespace` and those around it, from the inner one to
/// the outer one, but first skip the `skip` innermost ones.
fn look_up<T: Copy>(
    names: &HashMap<String, T>,
    name: &str,
    namespace: &str,
    skip: usize,
) -> Option<T> {
    let mut parts: Vec<_> = namespace
        .split('.')
        .filter(|part| !part.is_empty())
        .collect();
    parts.truncate(parts.len().checked_sub(skip)?);
    loop {
        if let Some(found) = names.get(&qualified(&parts.join("."), name)) {
            return Some(*found);
        }
        parts.pop()?;
    }
}

/// A table or struct that is defined or used.
struct StructEntry {
    /// As written in its definition, or where it is used first.
    name: String,
    /// The position in [`Schema::objects`], if it is defined.
    object: Option<usize>,
    /// Whether it is a struct, as far as is known.
    is_struct: bool,
    /// Of the fields so far, if it is a struct.
    alignment: u32,
    has_size: bool,
    /// Where it is used first.
    span: Option<Span>,
}

struct Resolver<'a> {
    schema: &'a mut Schema,
    structs: Vec<StructEntry>,
    /// The position of each name in `structs`. A table or struct without a
    /// definition so far is found by the name that is used, not by a full one.
    struct_names: HashMap<String, usize>,
    /// The position of each full name in [`Schema::enums`].
    enum_names: HashMap<String, usize>,
    /// The full names of all complete definitions.
    types: HashSet<String>,
    services: HashSet<String>,
    /// The attributes that can be used.
    attributes: HashSet<String>,
    root: Option<usize>,
}

/// What is known about a field so far. Until [`Resolver::finish`] the `index` of
/// a type that counts as a table is a position in `Resolver::structs`.
struct FieldType {
    base: BaseType,
    /// Of a vector or an array.
    element: Option<BaseType>,
    index: Option<usize>,
}

impl FieldType {
    fn new(ty: &Type) -> Self {
        Self {
            base: ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE),
            element: ty.element_type,
            index: ty.index.and_then(|index| usize::try_from(index).ok()),
        }
    }

    fn is_vector(&self) -> bool {
        matches!(
            self.base,
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64
        )
    }

    fn is_array(&self) -> bool {
        self.base == BaseType::BASE_TYPE_ARRAY
    }

    fn is_string(&self) -> bool {
        self.base == BaseType::BASE_TYPE_STRING
    }

    /// The type itself, or the one of the elements of a vector or array.
    fn single(&self) -> BaseType {
        self.element.unwrap_or(self.base)
    }

    /// The table or struct that this is or has as elements.
    fn struct_entry(&self) -> Option<usize> {
        let is_struct = self.single() == BaseType::BASE_TYPE_TABLE;
        self.index.filter(|_| is_struct)
    }

    /// The enum or union that this is or has as elements.
    fn enum_index(&self) -> Option<usize> {
        let is_struct = self.single() == BaseType::BASE_TYPE_TABLE;
        self.index.filter(|_| !is_struct)
    }

    /// How messages name the type.
    fn describe(&self) -> &'static str {
        type_name(self.base)
    }
}

/// The fields of a table or struct so far.
#[derive(Default)]
struct Fields {
    list: Vec<Field>,
    /// The `id` attribute of each one.
    ids: Vec<Option<String>>,
    names: HashMap<String, usize>,
    has_key: bool,
}

impl Fields {
    fn add(&mut self, field: Field, id: Option<String>) -> Result<()> {
        let name = text(&field.name).to_string();
        if self.names.contains_key(&name) {
            let message = format!("field already exists: {name}");
            return Err(invalid(message, field.span.as_ref()));
        }
        self.names.insert(name, self.list.len());
        self.list.push(field);
        self.ids.push(id);
        Ok(())
    }
}

impl Resolver<'_> {
    // -----------------------------------------------------------------------
    // Names
    // -----------------------------------------------------------------------

    /// Upstream's `LookupCreateStruct` for the use of a name.
    fn find_struct(&self, name: &str, namespace: &str) -> Option<usize> {
        let undefined = |entry: &&usize| self.structs[**entry].object.is_none();
        let full_name = qualified(namespace, name);
        let in_advance = self.struct_names.get(name).filter(undefined);
        in_advance
            .or_else(|| self.struct_names.get(&full_name))
            .copied()
            .or_else(|| look_up(&self.struct_names, name, namespace, 1))
    }

    /// Use a table or struct, which may be defined later.
    fn use_struct(&mut self, name: &str, namespace: &str, span: Option<&Span>) -> usize {
        if let Some(entry) = self.find_struct(name, namespace) {
            return entry;
        }
        self.struct_names
            .insert(name.to_string(), self.structs.len());
        self.structs.push(StructEntry {
            name: name.to_string(),
            object: None,
            is_struct: false,
            alignment: 1,
            has_size: false,
            span: span.cloned(),
        });
        self.structs.len() - 1
    }

    /// Upstream's `StartStruct`.
    fn define_struct(&mut self, index: usize, namespace: &str) -> Result<usize> {
        let object = &self.schema.objects[index];
        let name = text(&object.name);
        let full_name = qualified(namespace, name);
        let is_undefined = |entry: &usize| self.structs[*entry].object.is_none();
        let in_advance = self.struct_names.get(name).copied().filter(is_undefined);
        let entry = match in_advance.or_else(|| self.struct_names.get(&full_name).copied()) {
            Some(entry) if !is_undefined(&entry) => {
                let message = format!("datatype already exists: {full_name}");
                return Err(invalid(message, object.span.as_ref()));
            }
            Some(entry) => entry,
            None => {
                self.structs.push(StructEntry {
                    name: String::new(),
                    object: None,
                    is_struct: false,
                    alignment: 1,
                    has_size: false,
                    span: None,
                });
                self.structs.len() - 1
            }
        };
        if in_advance.is_some() {
            self.struct_names.remove(name);
        }
        self.struct_names.insert(full_name, entry);
        let definition = &mut self.structs[entry];
        definition.name = name.to_string();
        definition.object = Some(index);
        definition.is_struct = object.is_struct;
        Ok(entry)
    }

    /// Enter the name of a complete definition.
    fn add_type(&mut self, full_name: String, span: Option<&Span>) -> Result<()> {
        if self.types.contains(&full_name) {
            let message = format!("datatype already exists: {full_name}");
            return Err(invalid(message, span));
        }
        self.types.insert(full_name);
        Ok(())
    }

    fn check_attributes(&self, attributes: Option<&Attributes>, span: Option<&Span>) -> Result<()> {
        let mut entries = attributes.iter().flat_map(|attributes| &attributes.entries);
        let unknown = entries.find(|entry| !self.attributes.contains(text(&entry.key)));
        match unknown {
            Some(entry) => Err(invalid(
                format!(
                    "user define attributes must be declared before use: {}",
                    text(&entry.key)
                ),
                span,
            )),
            None => Ok(()),
        }
    }

    /// Find out what the name in `ty` stands for.
    fn resolve_type(&mut self, ty: &mut Type, namespace: &str, span: Option<&Span>) {
        let Some(name) = ty.unresolved_name.take() else {
            return;
        };
        let (base_type, size, index) = match look_up(&self.enum_names, &name, namespace, 0) {
            Some(index) => {
                let enum_def = &self.schema.enums[index];
                let base_type = if enum_def.is_union {
                    BaseType::BASE_TYPE_UNION
                } else {
                    underlying_type(enum_def)
                };
                let size = base_type.byte_size().filter(|_| base_type.is_scalar());
                (base_type, size, index)
            }
            None => {
                let entry = self.use_struct(&name, namespace, span);
                (BaseType::BASE_TYPE_TABLE, None, entry)
            }
        };
        let size = size.or(Some(4));
        ty.index = i32::try_from(index).ok();
        match ty.base_type {
            Some(BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_ARRAY) => {
                ty.element_type = Some(base_type);
                ty.element_size = size;
            }
            _ => {
                ty.base_type = Some(base_type);
                ty.base_size = size;
            }
        }
    }

    // -----------------------------------------------------------------------
    // Enums and unions
    // -----------------------------------------------------------------------

    /// Upstream's `ParseEnum`.
    fn enumeration(&mut self, index: usize) -> Result<()> {
        let enum_def = &mut self.schema.enums[index];
        let is_union = enum_def.is_union;
        let span = enum_def.span.clone();
        let span = span.as_ref();
        let namespace = namespace_of(&enum_def.namespace);
        let full_name = qualified(&namespace, text(&enum_def.name));
        // The type counts as this one until it is known.
        let written_type = enum_def.underlying_type.replace(Type {
            base_type: Some(if is_union {
                BaseType::BASE_TYPE_U_TYPE
            } else {
                BaseType::BASE_TYPE_INT
            }),
            ..Type::default()
        });
        if self.enum_names.contains_key(&full_name) {
            let message = format!("enum already exists: {full_name}");
            return Err(invalid(message, span));
        }
        self.enum_names.insert(full_name.clone(), index);

        if let Some(mut ty) = written_type {
            self.resolve_type(&mut ty, &namespace, span);
            let base_type = ty.base_type.unwrap_or(BaseType::BASE_TYPE_NONE);
            let is_integer = base_type.is_scalar() && !is_float(base_type);
            if !is_integer || base_type == BaseType::BASE_TYPE_BOOL {
                let kind = if is_union { "union" } else { "enum" };
                let message = format!("underlying {kind} type must be integral");
                return Err(invalid(message, ty.span.as_ref().or(span)));
            }
            self.schema.enums[index].underlying_type = Some(Type {
                base_type: Some(base_type),
                ..Type::default()
            });
        }

        let enum_def = &self.schema.enums[index];
        let attributes = enum_def.attributes.as_ref();
        self.check_attributes(attributes, span)?;
        if constant(attributes, "force_align").is_some() {
            let message = "`force_align` is not a valid attribute for Enums. ";
            return Err(invalid(message, span));
        }
        let is_bit_flags = constant(attributes, "bit_flags").is_some();
        let base_type = underlying_type(enum_def);

        let mut values = std::mem::take(&mut self.schema.enums[index].values);
        self.enum_values(&mut values, base_type, &namespace)?;
        if is_bit_flags {
            apply_bit_flags(&mut values, base_type)?;
        }
        check_lowest_value(&values, base_type)?;
        self.schema.enums[index].values = values;
        self.add_type(full_name, span)
    }

    fn enum_values(
        &mut self,
        values: &mut [EnumVal],
        base_type: BaseType,
        namespace: &str,
    ) -> Result<()> {
        let mut names = HashSet::new();
        let mut last = None;
        for value in values {
            let span = value.span.as_ref();
            if let Some(ty) = value.union_type.as_mut() {
                match ty.unresolved_name.take_if(|_| ty.span.is_none()) {
                    // Without a type of its own a variant is named after its
                    // table, even if there is an enum of that name.
                    Some(name) => {
                        let entry = self.use_struct(&name, namespace, span);
                        ty.index = i32::try_from(entry).ok();
                    }
                    None => self.resolve_type(ty, namespace, span),
                }
                let is_allowed = matches!(
                    ty.base_type,
                    Some(BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRING)
                );
                if !is_allowed {
                    let message = "union value type may only be table/struct/string";
                    return Err(invalid(message, span));
                }
            }
            let number = match (value.unresolved_value.take(), last) {
                (Some(text), _) => {
                    let wide = match base_type {
                        BaseType::BASE_TYPE_U_LONG => BaseType::BASE_TYPE_U_LONG,
                        _ => BaseType::BASE_TYPE_LONG,
                    };
                    let does_not_fit = |_| format!("enum value does not fit, \"{text}\"");
                    integer_of(&text, wide)
                        .map_err(does_not_fit)
                        .map_err(|message| invalid(message, span))?
                }
                (None, Some(last)) => last + 1,
                (None, None) => 0,
            };
            self.check_attributes(value.attributes.as_ref(), span)?;
            let (low, high) = limits(base_type);
            if !(low..=high).contains(&number) {
                let message =
                    format!("enum value does not fit, \"{number}\" out of [{low}; {high}]");
                return Err(invalid(message, span));
            }
            last = Some(number);
            value.value = Some(stored(number));
            // Such as `A_B` for the table `A.B`.
            let name = text(&value.name).replace('.', "_");
            if names.contains(&name) {
                let message = format!("enum value already exists: {name}");
                return Err(invalid(message, span));
            }
            names.insert(name);
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Tables and structs
    // -----------------------------------------------------------------------

    /// Upstream's `ParseDecl`.
    fn object(&mut self, index: usize) -> Result<()> {
        let namespace = namespace_of(&self.schema.objects[index].namespace);
        let entry = self.define_struct(index, &namespace)?;
        let object = &mut self.schema.objects[index];
        let is_struct = object.is_struct;
        let written = std::mem::take(&mut object.fields);
        let object = &self.schema.objects[index];
        self.check_attributes(object.attributes.as_ref(), object.span.as_ref())?;

        let mut fields = Fields::default();
        for field in written {
            self.field(field, entry, &namespace, &mut fields)?;
        }
        if is_struct {
            self.check_struct(entry, index)?;
        } else {
            assign_ids(&self.schema.objects[index], &mut fields)?;
        }
        check_clashes(&fields)?;
        let object = &self.schema.objects[index];
        let full_name = qualified(&namespace, text(&object.name));
        let span = object.span.clone();
        self.schema.objects[index].fields = fields.list;
        self.add_type(full_name, span.as_ref())
    }

    fn check_struct(&mut self, entry: usize, index: usize) -> Result<()> {
        let object = &self.schema.objects[index];
        let StructEntry {
            alignment,
            has_size,
            ..
        } = self.structs[entry];
        let attributes = object.attributes.as_ref();
        if let Some(text) = constant(attributes, "force_align") {
            let forced = integer_of(text, BaseType::BASE_TYPE_U_BYTE).ok();
            let forced = forced.and_then(|forced| u32::try_from(forced).ok());
            let forced = forced.filter(|forced| {
                forced.is_power_of_two() && (alignment..=MAX_ALIGNMENT).contains(forced)
            });
            let forced = forced.ok_or_else(|| {
                let message = format!(
                    "unexpected force_align value '{text}', alignment must be a power of two \
                     integer ranging from the type's natural alignment {alignment} to \
                     {MAX_ALIGNMENT}"
                );
                invalid(message, object.span.as_ref())
            })?;
            self.structs[entry].alignment = forced;
        }
        if !has_size {
            return Err(invalid("size 0 structs not allowed", object.span.as_ref()));
        }
        Ok(())
    }

    /// Upstream's `ParseField` for a field of the table or struct `owner`.
    fn field(
        &mut self,
        mut field: Field,
        owner: usize,
        namespace: &str,
        fields: &mut Fields,
    ) -> Result<()> {
        let name = text(&field.name).to_string();
        let span = field.span.clone();
        let span = span.as_ref();
        let in_struct = self.structs[owner].is_struct;
        if self.find_struct(&name, namespace).is_some() {
            let message = "field name can not be the same as table/struct name";
            return Err(invalid(message, span));
        }
        let mut written_type = field.type_.take().unwrap_or_default();
        self.resolve_type(&mut written_type, namespace, span);
        let ty = FieldType::new(&written_type);
        if in_struct {
            self.add_to_struct(owner, &ty, span)?;
        } else if ty.is_array() {
            let message = "fixed-length array in table must be wrapped in struct";
            return Err(invalid(message, span));
        }

        let default = match field.unresolved_default.take() {
            Some(default) => Some(
                self.default_constant(&default, &ty, &name, namespace)
                    .map_err(|message| invalid(message, span))?,
            ),
            None => None,
        };
        let constant_text = default.as_ref().map_or("0", |(text, _)| text.as_str());
        let is_entry_struct =
            |entry: Option<usize>| entry.is_some_and(|entry| self.structs[entry].is_struct);
        let is_struct = !ty.is_vector() && !ty.is_array() && is_entry_struct(ty.struct_entry());
        if in_struct && constant_text != "0" {
            let message = "default values are not supported for struct fields, table fields, or \
                           in structs.";
            return Err(invalid(message, span));
        }

        self.check_attributes(field.attributes.as_ref(), span)?;
        let attributes = field.attributes.as_ref();
        let has = |name: &str| constant(attributes, name).is_some();
        check_hash(&ty, attributes).map_err(|message| invalid(message, span))?;
        self.check_64_bit(&ty, attributes)
            .map_err(|message| invalid(message, span))?;

        let is_scalar = ty.base.is_scalar();
        let is_optional = is_scalar && constant_text == "null";
        if !in_struct && has("required") && is_scalar {
            let message = if is_optional {
                "Fields cannot be both optional and required."
            } else {
                "only non-scalar fields in tables may be 'required'"
            };
            return Err(invalid(message, span));
        }
        if in_struct && (has("required") || has("optional")) {
            return Err(invalid("struct fields are always required", span));
        }
        if has("key") {
            if fields.has_key {
                return Err(invalid("only one field may be set as 'key'", span));
            }
            fields.has_key = true;
            let is_valid = !ty.is_vector()
                && (ty.single().is_scalar()
                    || ty.is_string()
                    || is_entry_struct(ty.struct_entry()));
            if !is_valid {
                let message = "'key' field must be string, scalar type or fixed size array of \
                               scalars";
                return Err(invalid(message, span));
            }
            if is_optional {
                let message = "only a non-optional scalar field can be used as a 'key' field";
                return Err(invalid(message, span));
            }
        }
        self.check_enum_default(&ty, constant_text, &name)
            .map_err(|message| invalid(message, span))?;
        if in_struct && has("deprecated") {
            return Err(invalid("can't deprecate fields in a struct", span));
        }
        check_cpp_attributes(&ty, is_struct, attributes).map_err(|m| invalid(m, span))?;
        if let Some(value) = attribute_text(attributes, "nested_flatbuffer") {
            let root = value.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
            let Some(root) = root else {
                let message = "nested_flatbuffer attribute must be a string (the root type)";
                return Err(invalid(message, span));
            };
            if !ty.is_vector() || ty.element != Some(BaseType::BASE_TYPE_U_BYTE) {
                let message = "nested_flatbuffer attribute may only apply to a vector of ubyte";
                return Err(invalid(message, span));
            }
            field.nested_table = Some(self.use_struct(root, namespace, span));
        }
        if has("flexbuffer")
            && (!ty.is_vector()
                || ty.element != Some(BaseType::BASE_TYPE_U_BYTE)
                || has("vector64"))
        {
            let message = "flexbuffer attribute may only apply to a vector of ubyte";
            return Err(invalid(message, span));
        }

        let id = constant(attributes, "id").map(str::to_string);
        if ty.single() == BaseType::BASE_TYPE_UNION {
            let (type_field, type_id) = self.type_field(&field, &ty, id.as_deref())?;
            fields.add(type_field, type_id)?;
        }

        field.is_required = has("required");
        field.is_deprecated = has("deprecated");
        field.is_key = has("key");
        field.is_offset_64 = has("offset64") || has("vector64");
        if has("vector64") {
            written_type.base_type = Some(BaseType::BASE_TYPE_VECTOR64);
            written_type.base_size = Some(8);
        }
        if has("cpp_type") && !has("cpp_ptr_type") {
            // A plain pointer unless the schema says otherwise.
            let mut attributes = field.attributes.take().unwrap_or_default();
            attributes.entries.push(KeyValue {
                key: Some("cpp_ptr_type".to_string()),
                value: Some("naked".to_string()),
            });
            field.attributes = Some(attributes);
        }
        if let Some((text, enum_value)) = default.filter(|_| !in_struct) {
            field.is_optional = is_optional;
            set_default(&mut field, &ty, text, enum_value).map_err(|m| invalid(m, span))?;
        }
        field.type_ = Some(written_type);
        fields.add(field, id)
    }

    /// Check the type of a field in a struct, and add its size.
    fn add_to_struct(&mut self, owner: usize, ty: &FieldType, span: Option<&Span>) -> Result<()> {
        let entry = ty.struct_entry().filter(|_| !ty.is_vector());
        let entry = entry.map(|entry| &self.structs[entry]);
        if let Some(entry) = entry.filter(|entry| entry.object.is_none()) {
            let message = format!(
                "Incomplete type in struct is not allowed, type name: {}",
                entry.name
            );
            return Err(invalid(message, span));
        }
        let (alignment, has_size) = match entry {
            Some(entry) if entry.is_struct => (entry.alignment, entry.has_size),
            None if !ty.is_vector() && ty.single().is_scalar() => {
                (ty.single().byte_size().unwrap_or(1), true)
            }
            _ => {
                let message = "structs may contain only scalar or struct fields";
                return Err(invalid(message, span));
            }
        };
        let owner = &mut self.structs[owner];
        owner.alignment = owner.alignment.max(alignment);
        owner.has_size |= has_size;
        Ok(())
    }

    /// The field that says which type the union `field` has.
    fn type_field(
        &self,
        field: &Field,
        ty: &FieldType,
        id: Option<&str>,
    ) -> Result<(Field, Option<String>)> {
        let name = text(&field.name);
        let id = match id {
            Some(text) => {
                let number = integer_of(text, BaseType::BASE_TYPE_U_SHORT);
                let number = number.ok().filter(|number| *number > 0).ok_or_else(|| {
                    let message = format!(
                        "a union type effectively adds two fields with non-negative ids, its id \
                         must be that of the second field (the first field is the type field and \
                         not explicitly declared in the schema); field: {name}, id: {text}"
                    );
                    invalid(message, field.span.as_ref())
                })?;
                Some((number - 1).to_string())
            }
            None => None,
        };
        let union_def = ty.index.and_then(|index| self.schema.enums.get(index));
        let base_type = union_def.map_or(BaseType::BASE_TYPE_U_TYPE, underlying_type);
        let base_type = base_type.of_union_type_field();
        let index = ty.index.and_then(|index| i32::try_from(index).ok());
        let type_ = if ty.is_vector() {
            Type {
                base_type: Some(BaseType::BASE_TYPE_VECTOR),
                base_size: Some(4),
                element_type: Some(base_type),
                element_size: base_type.byte_size(),
                index,
                ..Type::default()
            }
        } else {
            Type {
                base_type: Some(base_type),
                base_size: base_type.byte_size(),
                index,
                ..Type::default()
            }
        };
        let type_field = Field {
            name: Some(format!("{name}_type")),
            type_: Some(type_),
            is_deprecated: constant(field.attributes.as_ref(), "deprecated").is_some(),
            ..Field::default()
        };
        Ok((type_field, id))
    }

    /// Check the attributes `vector64` and `offset64`.
    fn check_64_bit(
        &self,
        ty: &FieldType,
        attributes: Option<&Attributes>,
    ) -> std::result::Result<(), &'static str> {
        let has_long_length = constant(attributes, "vector64").is_some();
        if has_long_length && !ty.is_vector() {
            return Err("`vector64` attribute can only be applied on vectors.");
        }
        if !has_long_length && constant(attributes, "offset64").is_none() {
            return Ok(());
        }
        if !ty.is_string() && !ty.is_vector() {
            return Err("only string and vectors can have `offset64` attribute applied");
        }
        let is_plain = match (ty.struct_entry(), ty.enum_index()) {
            (Some(entry), _) => self.structs[entry].is_struct,
            (None, Some(_)) => false,
            (None, None) => ty.single().is_scalar(),
        };
        if ty.is_vector() && !is_plain {
            return Err("only vectors of scalars are allowed to be 64-bit.");
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Defaults
    // -----------------------------------------------------------------------

    /// Upstream's `ParseSingleValue`: the constant that a default stands for,
    /// and its name if it is one value of the field's enum.
    fn default_constant(
        &self,
        default: &DefaultValue,
        ty: &FieldType,
        name: &str,
        namespace: &str,
    ) -> std::result::Result<(String, Option<String>), String> {
        let text = default.text.as_str();
        let is_scalar = ty.base.is_scalar();
        let cannot_assign = |start: &str| {
            Err(format!(
                "Cannot assign token starting with '{start}' to value of <{}> type.",
                ty.describe()
            ))
        };
        let mismatch = |found: &str| {
            Err(format!(
                "type mismatch: expecting: {}, found: {found}, name: {name}, value: {text}",
                ty.describe()
            ))
        };
        if let Some(function) = default.functions.first().filter(|_| !is_float(ty.base)) {
            return Err(format!(
                "{function}: type of argument mismatch, expecting: double, found: {}, name: {name}",
                ty.describe()
            ));
        }
        let mut enum_value = None;
        let mut constant = match default.kind {
            DefaultKind::EmptyVector if ty.is_vector() => "[]".to_string(),
            DefaultKind::EmptyVector => return cannot_assign("["),
            DefaultKind::String | DefaultKind::PlainString if ty.is_string() => text.to_string(),
            DefaultKind::String | DefaultKind::PlainString if !is_scalar => {
                return mismatch("string")
            }
            DefaultKind::String => {
                return Err(format!(
                    "type mismatch or invalid value, an initializer of non-string field must be \
                     trivial ASCII string: type: {}, name: {name}, value: {text}",
                    ty.describe()
                ))
            }
            DefaultKind::Integer if !is_scalar => return mismatch("int"),
            DefaultKind::Float if !is_float(ty.base) => return cannot_assign("float constant"),
            DefaultKind::Integer | DefaultKind::Float => number(text, ty.base)?,
            DefaultKind::Identifier if !is_scalar => return cannot_assign(text),
            DefaultKind::Identifier | DefaultKind::PlainString => {
                let is_bool = ty.base == BaseType::BASE_TYPE_BOOL;
                let is_name = text.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_');
                match text {
                    "true" if is_bool => "1".to_string(),
                    "false" if is_bool => "0".to_string(),
                    "null" => "null".to_string(),
                    _ if is_name && !is_bool && !is_float(ty.base) => {
                        if ty.enum_index().is_some() && !text.contains(' ') {
                            enum_value = Some(text.to_string());
                        }
                        self.enum_constant(text, ty, namespace)?
                    }
                    _ => number(text.trim_end_matches(' '), ty.base)?,
                }
            }
        };
        for function in default.functions.iter().rev() {
            let argument = float_of(&constant, BaseType::BASE_TYPE_DOUBLE)?;
            constant = call(function, argument).ok_or_else(|| {
                format!(
                    "Unknown conversion function: {function}, field name: {name}, value: \
                     {constant}"
                )
            })?;
        }
        Ok((constant, enum_value))
    }

    /// Upstream's `ParseEnumFromString`: one or more names, such as `Red Blue`.
    /// Without an enum type each has its enum in front, as in `Color.Red`.
    fn enum_constant(
        &self,
        names: &str,
        ty: &FieldType,
        namespace: &str,
    ) -> std::result::Result<String, String> {
        let mut bits = 0;
        for name in names.split(' ') {
            let (index, value_name) = match ty.enum_index() {
                Some(index) => (index, name),
                None => {
                    let (enum_name, value_name) = name
                        .split_once('.')
                        .ok_or("enum values need to be qualified by an enum type")?;
                    let index = look_up(&self.enum_names, enum_name, namespace, 0)
                        .ok_or_else(|| format!("unknown enum: {enum_name}"))?;
                    (index, value_name)
                }
            };
            let mut values = self.schema.enums[index].values.iter();
            let value = values.find(|value| text(&value.name).replace('.', "_") == value_name);
            let value = value.ok_or_else(|| format!("unknown enum value: {name}"))?;
            bits |= value.value.unwrap_or(0);
        }
        let is_signed = limits(ty.base).0 < 0;
        let value = if is_signed {
            i128::from(bits)
        } else {
            i128::from(bits as u64)
        };
        number(&value.to_string(), ty.base)
    }

    /// The default of an enum field, 0 if there is none, must be a value of it.
    fn check_enum_default(
        &self,
        ty: &FieldType,
        constant_text: &str,
        name: &str,
    ) -> std::result::Result<(), String> {
        let Some(index) = ty.enum_index() else {
            return Ok(());
        };
        let enum_def = &self.schema.enums[index];
        let enum_name = text(&enum_def.name);
        let mut values = enum_def.values.iter();
        if constant_text == "null" {
            if values.any(|value| text(&value.name) == "null") {
                return Err(format!(
                    "the default 'null' is reserved for declaring optional scalar fields, it \
                     conflicts with declaration of enum '{enum_name}'."
                ));
            }
            return Ok(());
        }
        // Other types cannot have a default that is a number.
        let is_bit_flags = constant(enum_def.attributes.as_ref(), "bit_flags").is_some();
        if ty.is_vector() || enum_def.is_union || is_bit_flags {
            return Ok(());
        }
        let default = integer_of(constant_text, ty.single()).map(stored)?;
        if !values.any(|value| value.value == Some(default)) {
            return Err(format!(
                "default value of `{constant_text}` for field `{name}` is not part of enum \
                 `{enum_name}`."
            ));
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // Services and the root type
    // -----------------------------------------------------------------------

    /// Upstream's `ParseService`.
    fn service(&mut self, index: usize) -> Result<()> {
        let service = &mut self.schema.services[index];
        let mut calls = std::mem::take(&mut service.calls);
        let service = &self.schema.services[index];
        let span = service.span.as_ref();
        let namespace = namespace_of(&service.namespace);
        let name = text(&service.name);
        let full_name = qualified(&namespace, name);
        if self.services.contains(&full_name) {
            let message = format!("service already exists: {name}");
            return Err(invalid(message, span));
        }
        self.services.insert(full_name);
        self.check_attributes(service.attributes.as_ref(), span)?;
        let mut names = HashSet::new();
        for call in &mut calls {
            let span = call.span.as_ref();
            let mut resolve = |table: Option<&Object>| {
                let mut ty = Type {
                    unresolved_name: table.and_then(|table| table.name.clone()),
                    ..Type::default()
                };
                self.resolve_type(&mut ty, &namespace, span);
                let entry = FieldType::new(&ty).struct_entry();
                let entry = entry.filter(|entry| !self.structs[*entry].is_struct);
                entry.and_then(|entry| i32::try_from(entry).ok())
            };
            call.request_index = resolve(call.request.as_ref());
            call.response_index = resolve(call.response.as_ref());
            if call.request_index.is_none() || call.response_index.is_none() {
                let message = "rpc request and response types must be tables";
                return Err(invalid(message, span));
            }
            let name = text(&call.name);
            if !names.insert(name.to_string()) {
                return Err(invalid(format!("rpc already exists: {name}"), span));
            }
            self.check_attributes(call.attributes.as_ref(), span)?;
        }
        self.schema.services[index].calls = calls;
        Ok(())
    }

    /// Upstream's `SetRootType`, which does not look in outer namespaces.
    fn root_type(&mut self, root_type: &RootType) -> Result<()> {
        let RootType {
            name,
            namespace,
            span,
        } = root_type;
        let full_name = qualified(namespace.as_deref().unwrap_or_default(), name);
        let entry = self.struct_names.get(name);
        let entry = entry.or_else(|| self.struct_names.get(&full_name));
        let entry =
            entry.ok_or_else(|| invalid(format!("unknown root type: {name}"), Some(span)))?;
        if self.structs[*entry].is_struct {
            return Err(invalid("root type must be a table", Some(span)));
        }
        self.root = Some(*entry);
        Ok(())
    }

    // -----------------------------------------------------------------------
    // The end
    // -----------------------------------------------------------------------

    /// Check that everything is defined, and use the final positions.
    fn finish(self) -> Result<()> {
        let mut objects = Vec::with_capacity(self.structs.len());
        for entry in &self.structs {
            let object = entry.object.ok_or_else(|| {
                let message = format!(
                    "type referenced but not defined (check namespace): {}",
                    entry.name
                );
                invalid(message, entry.span.as_ref())
            })?;
            objects.push((object, entry.is_struct));
        }
        let object_of = |entry: Option<i32>| {
            let entry = entry.and_then(|entry| usize::try_from(entry).ok())?;
            objects.get(entry).copied()
        };
        let position = |object: usize| i32::try_from(object).ok();

        let fields = self.schema.objects.iter_mut();
        for field in fields.flat_map(|object| &mut object.fields) {
            let entry = field.nested_table.and_then(|entry| objects.get(entry));
            field.nested_table = entry.map(|(object, _)| *object);
        }
        let fields = self.schema.objects.iter_mut();
        let fields = fields.flat_map(|object| &mut object.fields);
        let variants = self.schema.enums.iter_mut();
        let variants = variants.flat_map(|enum_def| &mut enum_def.values);
        let types = fields
            .filter_map(|field| field.type_.as_mut())
            .chain(variants.filter_map(|value| value.union_type.as_mut()));
        for ty in types {
            let single = match ty.element_type.as_mut() {
                Some(element) => Some(element),
                None => ty.base_type.as_mut(),
            };
            let single = single.filter(|single| **single == BaseType::BASE_TYPE_TABLE);
            if let (Some(single), Some((object, is_struct))) = (single, object_of(ty.index)) {
                ty.index = position(object);
                if is_struct {
                    *single = BaseType::BASE_TYPE_STRUCT;
                }
            }
        }
        let services = self.schema.services.iter_mut();
        for call in services.flat_map(|service| &mut service.calls) {
            for index in [&mut call.request_index, &mut call.response_index] {
                let table = object_of(*index).filter(|(_, is_struct)| !is_struct);
                *index = table.and_then(|(object, _)| position(object));
                if index.is_none() {
                    let message = "rpc request and response types must be tables";
                    return Err(invalid(message, call.span.as_ref()));
                }
            }
        }
        if let Some((object, is_struct)) = self.root.map(|entry| objects[entry]) {
            if is_struct {
                let span = self.schema.objects[object].span.as_ref();
                return Err(invalid("root type must be a table", span));
            }
            self.schema.root_table_index = Some(object);
            self.schema.root_table = Some(self.schema.objects[object].clone());
        }
        Ok(())
    }
}

fn underlying_type(enum_def: &Enum) -> BaseType {
    let ty = enum_def.underlying_type.as_ref();
    ty.and_then(|ty| ty.base_type)
        .unwrap_or(BaseType::BASE_TYPE_NONE)
}

/// A number as it is stored in the schema. A `ulong` above `i64::MAX` is the
/// `i64` with the same bits.
fn stored(number: i128) -> i64 {
    number as i64
}

/// The constant for a number that is written as `text`.
fn number(text: &str, base_type: BaseType) -> std::result::Result<String, String> {
    if !is_float(base_type) {
        return Ok(integer_of(text, base_type)?.to_string());
    }
    let value = float_of(text, base_type)?;
    Ok(if value.is_nan() { "nan" } else { text }.to_string())
}

/// The value of an attribute as it is written, with the quotes of a string.
fn attribute_text<'a>(attributes: Option<&'a Attributes>, name: &str) -> Option<&'a str> {
    let mut entries = attributes?.entries.iter();
    let entry = entries.find(|entry| entry.key.as_deref() == Some(name))?;
    Some(entry.value.as_deref().unwrap_or_default())
}

/// Replace the bit positions of a `bit_flags` enum by the values, which are what
/// a buffer has.
fn apply_bit_flags(values: &mut [EnumVal], base_type: BaseType) -> Result<()> {
    let width = 8 * i64::from(base_type.byte_size().unwrap_or(1));
    let is_signed = limits(base_type).0 < 0;
    for value in values {
        let bit = value.value.unwrap_or(0);
        if is_signed && bit == width - 1 {
            let message = "underlying type of bit_flags enum must be unsigned";
            return Err(invalid(message, value.span.as_ref()));
        }
        if !(0..width).contains(&bit) {
            let message = "bit flag out of range of underlying integral type";
            return Err(invalid(message, value.span.as_ref()));
        }
        value.value = Some(1 << bit);
    }
    Ok(())
}

/// Like upstream, only the lowest number must be unique.
fn check_lowest_value(values: &[EnumVal], base_type: BaseType) -> Result<()> {
    let is_ulong = base_type == BaseType::BASE_TYPE_U_LONG;
    let order = |value: &&EnumVal| {
        let value = value.value.unwrap_or(0);
        if is_ulong {
            i128::from(value as u64)
        } else {
            i128::from(value)
        }
    };
    let Some(lowest) = values.iter().min_by_key(order) else {
        return Ok(());
    };
    let mut same = values.iter().filter(|value| value.value == lowest.value);
    if let (Some(first), Some(second)) = (same.next(), same.next()) {
        let message = format!(
            "all enum values must be unique: {} and {} are both {}",
            text(&first.name),
            text(&second.name),
            lowest.value.unwrap_or(0)
        );
        return Err(invalid(message, second.span.as_ref()));
    }
    Ok(())
}

fn check_hash(ty: &FieldType, attributes: Option<&Attributes>) -> std::result::Result<(), String> {
    let Some(name) = constant(attributes, "hash") else {
        return Ok(());
    };
    let base_type = if ty.is_vector() { ty.single() } else { ty.base };
    let bits = match base_type {
        BaseType::BASE_TYPE_SHORT | BaseType::BASE_TYPE_U_SHORT => 16,
        BaseType::BASE_TYPE_INT | BaseType::BASE_TYPE_U_INT => 32,
        BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => 64,
        _ => {
            return Err(
                "only short, ushort, int, uint, long and ulong data types support hashing."
                    .to_string(),
            )
        }
    };
    if name != format!("fnv1_{bits}") && name != format!("fnv1a_{bits}") {
        return Err(format!(
            "Unknown hashing algorithm for {bits} bit types: {name}"
        ));
    }
    Ok(())
}

/// Attributes for generated C++ code that apply only to some fields.
fn check_cpp_attributes(
    ty: &FieldType,
    is_struct: bool,
    attributes: Option<&Attributes>,
) -> std::result::Result<(), &'static str> {
    let has = |name: &str| constant(attributes, name).is_some();
    if has("cpp_type") && !has("hash") {
        return Err("cpp_type can only be used with a hashed field");
    }
    if has("shared") && !ty.is_string() {
        return Err("shared can only be defined on strings");
    }
    if has("native_custom_alloc") {
        return Err("native_custom_alloc can only be used with a table or struct definition");
    }
    let is_inline = is_struct || (ty.is_vector() && ty.struct_entry().is_some());
    if has("native_inline") && !is_inline {
        return Err(
            "'native_inline' can only be defined on structs, vector of structs or vector of tables",
        );
    }
    Ok(())
}

/// Store the constant `text` as the default of a table field.
fn set_default(
    field: &mut Field,
    ty: &FieldType,
    text: String,
    enum_value: Option<String>,
) -> std::result::Result<(), String> {
    if ty.is_vector() {
        field.default_string = Some(String::new());
    } else if ty.is_string() {
        field.default_string = Some(text);
    } else if text == "null" {
        // There is none.
    } else if is_float(ty.base) {
        // Checked as a value of the type, but kept as upstream reads it: exactly.
        float_of(&text, ty.base)?;
        field.default_real = Some(float_of(&text, BaseType::BASE_TYPE_DOUBLE)?);
        let digits = text.trim_start_matches(' ');
        let digits = digits.strip_prefix(['+', '-']).unwrap_or(digits);
        let is_name = digits.starts_with(|c: char| c.is_ascii_alphabetic());
        let is_whole = !is_name && !text.contains(['.', 'e', 'E', 'p', 'P']);
        let suffix = if is_whole { ".0" } else { "" };
        field.default_float_text = Some(text + suffix);
    } else {
        field.default_integer = Some(stored(integer_of(&text, ty.base)?));
        field.default_string = enum_value;
    }
    Ok(())
}

/// Use the `id` attributes, or number the fields of a table in their order.
fn assign_ids(object: &Object, fields: &mut Fields) -> Result<()> {
    let count = fields.ids.iter().flatten().count();
    if count == 0 {
        for (id, field) in fields.list.iter_mut().enumerate() {
            field.id = u32::try_from(id).ok();
        }
        return Ok(());
    }
    if count != fields.list.len() {
        let message = "either all fields or no fields must have an 'id' attribute";
        return Err(invalid(message, object.span.as_ref()));
    }
    let mut seen = HashSet::new();
    for (field, text_id) in fields.list.iter_mut().zip(fields.ids.iter().flatten()) {
        let name = text(&field.name);
        let id = integer_of(text_id, BaseType::BASE_TYPE_U_SHORT);
        let id = id.ok().and_then(|id| usize::try_from(id).ok());
        let id = id.ok_or_else(|| {
            let message =
                format!("field id's must be non-negative number, field: {name}, id: {text_id}");
            invalid(message, field.span.as_ref())
        })?;
        if id >= count || !seen.insert(id) {
            let message = format!(
                "field id's must be consecutive from 0, one is missing or set twice, field: \
                 {name}, id: {text_id}"
            );
            return Err(invalid(message, field.span.as_ref()));
        }
        field.id = u32::try_from(id).ok();
    }
    Ok(())
}

/// Reject a field whose name is also generated for another field, such as
/// `items_length` next to the vector `items`.
fn check_clashes(fields: &Fields) -> Result<()> {
    const SUFFIXES: [(&str, BaseType); 5] = [
        ("Type", BaseType::BASE_TYPE_UNION),
        ("_length", BaseType::BASE_TYPE_VECTOR),
        ("Length", BaseType::BASE_TYPE_VECTOR),
        ("_byte_vector", BaseType::BASE_TYPE_STRING),
        ("ByteVector", BaseType::BASE_TYPE_STRING),
    ];
    for field in &fields.list {
        let name = text(&field.name);
        for (suffix, base_type) in SUFFIXES {
            let other = name.strip_suffix(suffix);
            let other = other.and_then(|other| fields.names.get(other));
            let other = other.map(|index| &fields.list[*index]);
            let clash = other.filter(|other| {
                let ty = other.type_.as_ref();
                ty.and_then(|ty| ty.base_type) == Some(base_type)
            });
            if let Some(other) = clash {
                let message = format!(
                    "Field {name} would clash with generated functions for field {}",
                    text(&other.name)
                );
                return Err(invalid(message, field.span.as_ref()));
            }
        }
    }
    Ok(())
}
