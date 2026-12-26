use super::type_map::has_type_index;
use super::{field_offset, field_type_index, obj_byte_size, obj_min_align, type_index};
use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::BaseType;

use super::type_map;
use super::{type_visibility, CodeGenError, CodeGenOptions};
use crate::codegen::code_writer::CodeWriter;

/// Generate Rust code for the struct at `schema.objects[index]`.
pub fn generate(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    index: usize,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let obj = &schema.objects[index];
    let name = &obj.name;
    let current_ns = type_map::object_namespace(obj);
    let byte_size = obj_byte_size(obj)?;
    let min_align = obj_min_align(obj)?;

    let vis = type_visibility(obj.attributes.as_ref(), opts);

    type_map::gen_rust_doc_comment(w, obj.documentation.as_ref());
    w.line(&format!("// struct {name}, aligned to {min_align}"));
    w.line("#[repr(transparent)]");
    w.line("#[derive(Clone, Copy, PartialEq)]");
    w.line(&format!("{vis} struct {name}(pub [u8; {byte_size}]);"));
    w.blank();

    // Default impl
    w.block(&format!("impl Default for {name}"), |w| {
        w.block("fn default() -> Self", |w| {
            w.line(&format!("Self([0; {byte_size}])"));
        });
    });
    w.blank();

    // Debug impl
    w.block(&format!("impl ::core::fmt::Debug for {name}"), |w| {
        w.block(
            "fn fmt(&self, f: &mut ::core::fmt::Formatter) -> ::core::fmt::Result",
            |w| {
                w.line(&format!("f.debug_struct(\"{name}\")"));
                w.indent();
                for field in &obj.fields {
                    let accessor = type_map::rust_field_name(&field.name);
                    w.line(&format!(".field(\"{accessor}\", &self.{accessor}())"));
                }
                w.line(".finish()");
                w.dedent();
            },
        );
    });
    w.blank();

    w.line(&format!(
        "impl ::flatbuffers::SimpleToVerifyInSlice for {name} {{}}"
    ));
    w.blank();

    // Follow<'a> for T (returns &T)
    w.block(
        &format!("impl<'a> ::flatbuffers::Follow<'a> for {name}"),
        |w| {
            w.line(&format!("type Inner = &'a {name};"));
            w.line("#[inline]");
            w.block(
                "unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner",
                |w| {
                    w.line(&format!("unsafe {{ <&'a {name}>::follow(buf, loc) }}"));
                },
            );
        },
    );
    w.blank();

    // Follow<'a> for &T (returns &T)
    w.block(
        &format!("impl<'a> ::flatbuffers::Follow<'a> for &'a {name}"),
        |w| {
            w.line(&format!("type Inner = &'a {name};"));
            w.line("#[inline]");
            w.block(
                "unsafe fn follow(buf: &'a [u8], loc: usize) -> Self::Inner",
                |w| {
                    w.line(&format!(
                        "unsafe {{ ::flatbuffers::follow_cast_ref::<{name}>(buf, loc) }}"
                    ));
                },
            );
        },
    );
    w.blank();

    // Push impl
    w.block(&format!("impl<'b> ::flatbuffers::Push for {name}"), |w| {
        w.line(&format!("type Output = {name};"));
        w.line("#[inline]");
        w.block(
            "unsafe fn push(&self, dst: &mut [u8], _written_len: usize)",
            |w| {
                w.line(&format!(
                    "let src = unsafe {{ ::core::slice::from_raw_parts(self as *const {name} as *const u8, <Self as ::flatbuffers::Push>::size()) }};"
                ));
                w.line("dst.copy_from_slice(src);");
            },
        );
        w.line("#[inline]");
        w.block("fn alignment() -> ::flatbuffers::PushAlignment", |w| {
            w.line(&format!(
                "::flatbuffers::PushAlignment::new({min_align})"
            ));
        });
    });
    w.blank();

    // Verifiable impl
    w.block(
        &format!("impl<'a> ::flatbuffers::Verifiable for {name}"),
        |w| {
            w.line("#[inline]");
            w.block(
                "fn run_verifier(v: &mut ::flatbuffers::Verifier, pos: usize) -> Result<(), ::flatbuffers::InvalidFlatbuffer>",
                |w| {
                    w.line("v.in_buffer::<Self>(pos)");
                },
            );
        },
    );
    w.blank();

    if opts.rust_serialize {
        w.blank();
        w.block(&format!("impl ::serde::Serialize for {name}"), |w| {
            w.block(
                "fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>\nwhere S: ::serde::Serializer",
                |w| {
                    let n = obj.fields.len();
                    w.line("use ::serde::ser::SerializeStruct;");
                    let mutability = if n == 0 { "" } else { "mut " };
                    w.line(&format!(
                        "let {mutability}s = serializer.serialize_struct(\"{name}\", {n})?;"
                    ));
                    for field in &obj.fields {
                        let accessor = type_map::rust_field_name(&field.name);
                        w.line(&format!(
                            "s.serialize_field(\"{accessor}\", &self.{accessor}())?;"
                        ));
                    }
                    w.line("s.end()");
                },
            );
        });
    }

    w.blank();
    w.try_block(
        &format!("impl<'a> {name}"),
        |w| -> Result<(), CodeGenError> {
            gen_constructor(w, schema, current_ns, obj)?;
            w.blank();
            if opts.gen_name_constants {
                type_map::gen_fully_qualified_name(w, &obj.fully_qualified_name());
            }

            for field in &obj.fields {
                gen_field_getter(w, schema, current_ns, field)?;
                w.blank();
                gen_field_setter(w, schema, current_ns, field)?;
                w.blank();
            }

            if let Some(key_field) = find_key_field(obj) {
                gen_struct_key_methods(w, schema, current_ns, key_field, name)?;
            }
            Ok(())
        },
    )?;

    if opts.rust_pluggable_buffer {
        w.blank();
        w.block(
            &format!("unsafe impl<'a, B: ?Sized + __flatc_rs_runtime::FlatBufferRead> __flatc_rs_runtime::FollowIn<'a, B> for {name}"),
            |w| {
                w.line(&format!("type Inner = &'a {name};"));
                w.line("#[inline]");
                w.block("unsafe fn follow_in(buf: &'a B, loc: usize) -> Self::Inner", |w| {
                    w.line(&format!(
                        "__flatc_rs_runtime::follow_struct::<{name}, B>(buf, loc).expect(\"flatbuffer struct out of bounds\")"
                    ));
                });
            },
        );
    }

    // Object API: owned T type with pack/unpack
    if opts.gen_object_api {
        w.blank();
        gen_object_api(w, schema, index, opts)?;
    }
    Ok(())
}

/// Generate the `new(...)` constructor.
fn gen_constructor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    current_ns: &str,
    obj: &ResolvedObject,
) -> Result<(), CodeGenError> {
    if obj.fields.is_empty() {
        return Ok(());
    }

    let params: Vec<String> = obj
        .fields
        .iter()
        .map(|f| {
            let fname = type_map::rust_field_name(&f.name);
            let bt = f.type_.base_type;
            if bt == BaseType::BASE_TYPE_ARRAY {
                let (elem_type_str, fixed_len) = array_element_info(schema, current_ns, f)?;
                Ok(format!("{fname}: &[{elem_type_str}; {fixed_len}]"))
            } else if bt == BaseType::BASE_TYPE_STRUCT {
                let ftype = field_rust_type(schema, current_ns, f)?;
                Ok(format!("{fname}: &{ftype}"))
            } else {
                let ftype = field_rust_type(schema, current_ns, f)?;
                Ok(format!("{fname}: {ftype}"))
            }
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;

    let byte_size = obj_byte_size(obj)?;
    w.line("#[allow(clippy::too_many_arguments)]");
    w.line("pub fn new(");
    w.indent();
    for param in params {
        w.line(&format!("{param},"));
    }
    w.dedent();
    w.line(") -> Self {");
    w.indent();
    w.line(&format!("let mut s = Self([0; {byte_size}]);"));
    for field in &obj.fields {
        let fname = type_map::rust_field_name(&field.name);
        w.line(&format!("s.set_{fname}({fname});"));
    }
    w.line("s");
    w.dedent();
    w.line("}");
    Ok(())
}

/// Generate a getter for a struct field.
fn gen_field_getter(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
) -> Result<(), CodeGenError> {
    type_map::gen_rust_doc_comment(w, field.documentation.as_ref());
    let fname = type_map::rust_field_name(&field.name);
    let offset = field_offset(field)?;

    let bt = field.type_.base_type;

    // Array fields return ::flatbuffers::Array<'a, T, N>
    if bt == BaseType::BASE_TYPE_ARRAY {
        let (elem_type_str, fixed_len) = array_element_info(schema, current_ns, field)?;
        w.line(&format!(
            "pub fn {fname}(&'a self) -> ::flatbuffers::Array<'a, {elem_type_str}, {fixed_len}> {{"
        ));
        w.indent();
        w.line("// Safety:");
        w.line("// Created from a valid Table for this object");
        w.line("// Which contains a valid array in this slot");
        w.line("use ::flatbuffers::Follow;");
        w.line(&format!(
            "unsafe {{ ::flatbuffers::Array::follow(&self.0, {offset}) }}"
        ));
        w.dedent();
        w.line("}");
        return Ok(());
    }

    let ftype = field_rust_type(schema, current_ns, field)?;

    // Struct fields inside structs are read via nested struct accessor
    if bt == BaseType::BASE_TYPE_STRUCT {
        let struct_idx = field_type_index(field)?;
        let struct_name = type_map::resolve_object_name(schema, current_ns, struct_idx);
        let struct_size = obj_byte_size(&schema.objects[struct_idx])?;

        w.line(&format!("pub fn {fname}(&self) -> &{struct_name} {{"));
        w.indent();
        w.line("// Safety:");
        w.line("// Created from a valid Table for this object");
        w.line("// Which contains a valid struct in this slot");
        w.line(&format!(
            "unsafe {{ &*(self.0[{offset}..{offset}+{struct_size}].as_ptr() as *const {struct_name}) }}"
        ));
        w.dedent();
        w.line("}");
        return Ok(());
    }

    // Scalar or enum field.
    w.line(&format!("pub fn {fname}(&self) -> {ftype} {{"));
    w.indent();
    w.line(&format!(
        "let mut mem = ::core::mem::MaybeUninit::<<{ftype} as ::flatbuffers::EndianScalar>::Scalar>::uninit();"
    ));
    w.line("// Safety:");
    w.line("// Created from a valid Table for this object");
    w.line("// Which contains a valid value in this slot");
    w.line("::flatbuffers::EndianScalar::from_little_endian(unsafe {");
    w.indent();
    w.line("::core::ptr::copy_nonoverlapping(");
    w.indent();
    w.line(&format!("self.0[{offset}..].as_ptr(),"));
    w.line("mem.as_mut_ptr() as *mut u8,");
    w.line(&format!(
        "::core::mem::size_of::<<{ftype} as ::flatbuffers::EndianScalar>::Scalar>(),"
    ));
    w.dedent();
    w.line(");");
    w.line("mem.assume_init()");
    w.dedent();
    w.line("})");
    w.dedent();
    w.line("}");
    Ok(())
}

/// Generate a setter for a struct field.
fn gen_field_setter(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
) -> Result<(), CodeGenError> {
    let fname = type_map::rust_field_name(&field.name);
    let offset = field_offset(field)?;

    let bt = field.type_.base_type;

    // Array fields
    if bt == BaseType::BASE_TYPE_ARRAY {
        let et = field.type_.element_type_or_none();
        let (elem_type_str, fixed_len) = array_element_info(schema, current_ns, field)?;

        if et == BaseType::BASE_TYPE_STRUCT || has_type_index(field) {
            // Official flatc copies struct and enum arrays as their encoded bytes.
            let element_size = if et == BaseType::BASE_TYPE_STRUCT {
                let struct_idx = field_type_index(field)?;
                obj_byte_size(&schema.objects[struct_idx])?
            } else {
                et.scalar_byte_size()
            };
            let total_bytes = element_size * fixed_len;
            w.line(&format!(
                "pub fn set_{fname}(&mut self, x: &[{elem_type_str}; {fixed_len}]) {{"
            ));
            w.indent();
            w.line("// Safety:");
            w.line("// Created from a valid Table for this object");
            w.line("// Which contains a valid array in this slot");
            w.block("unsafe", |w| {
                w.line("::core::ptr::copy(");
                w.indent();
                w.line("x.as_ptr() as *const u8,");
                w.line(&format!("self.0.as_mut_ptr().add({offset}),"));
                w.line(&format!("{total_bytes},"));
                w.dedent();
                w.line(");");
            });
            w.dedent();
            w.line("}");
        } else {
            // Scalar/enum arrays: use emplace_scalar_array for endian safety
            w.line(&format!(
                "pub fn set_{fname}(&mut self, items: &[{elem_type_str}; {fixed_len}]) {{"
            ));
            w.indent();
            w.line("// Safety:");
            w.line("// Created from a valid Table for this object");
            w.line("// Which contains a valid array in this slot");
            w.line(&format!(
                "unsafe {{ ::flatbuffers::emplace_scalar_array(&mut self.0, {offset}, items) }};"
            ));
            w.dedent();
            w.line("}");
        }
        return Ok(());
    }

    // Struct fields inside structs
    if bt == BaseType::BASE_TYPE_STRUCT {
        let struct_idx = field_type_index(field)?;
        let struct_name = type_map::resolve_object_name(schema, current_ns, struct_idx);
        let struct_size = obj_byte_size(&schema.objects[struct_idx])?;

        w.line("#[allow(clippy::identity_op)]");
        w.line(&format!(
            "pub fn set_{fname}(&mut self, x: &{struct_name}) {{"
        ));
        w.indent();
        w.line(&format!(
            "self.0[{offset}..{offset} + {struct_size}].copy_from_slice(&x.0);"
        ));
        w.dedent();
        w.line("}");
        return Ok(());
    }

    let ftype = field_rust_type(schema, current_ns, field)?;

    // Scalar or enum field.
    w.line(&format!("pub fn set_{fname}(&mut self, x: {ftype}) {{"));
    w.indent();
    w.line("let x_le = ::flatbuffers::EndianScalar::to_little_endian(x);");
    w.line("// Safety:");
    w.line("// Created from a valid Table for this object");
    w.line("// Which contains a valid value in this slot");
    w.block("unsafe", |w| {
        w.line("::core::ptr::copy_nonoverlapping(");
        w.indent();
        w.line("&x_le as *const _ as *const u8,");
        w.line(&format!("self.0[{offset}..].as_mut_ptr(),"));
        w.line(&format!(
            "::core::mem::size_of::<<{ftype} as ::flatbuffers::EndianScalar>::Scalar>(),"
        ));
        w.dedent();
        w.line(");");
    });
    w.dedent();
    w.line("}");
    Ok(())
}

/// Get the Rust type string for a struct field (scalars only, or nested struct reference).
fn field_rust_type(
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
) -> Result<String, CodeGenError> {
    let bt = field.type_.base_type;

    if bt == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field)?;
        return Ok(type_map::resolve_object_name(schema, current_ns, idx));
    }

    // Check if this is an enum-typed field
    if type_map::is_scalar(bt) && has_type_index(field) {
        let enum_idx = field_type_index(field)?;
        return Ok(type_map::resolve_enum_name(schema, current_ns, enum_idx));
    }

    Ok(type_map::scalar_rust_type(bt).to_string())
}

/// Get the element Rust type name and fixed length for an array field.
fn array_element_info(
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
) -> Result<(String, usize), CodeGenError> {
    let ty = &field.type_;
    let et = ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE);
    let fixed_len = ty.fixed_length.ok_or_else(|| {
        CodeGenError::Internal(format!("array field '{}' has no fixed_length", field.name))
    })? as usize;

    let elem_type_str = if et == BaseType::BASE_TYPE_STRUCT {
        let idx = type_index(ty, "array element struct lookup")?;
        type_map::resolve_object_name(schema, current_ns, idx)
    } else if type_map::is_scalar(et) {
        // Check for enum index on the array type
        if let Some(idx) = ty.index {
            if idx >= 0 {
                type_map::resolve_enum_name(schema, current_ns, idx as usize)
            } else {
                type_map::scalar_rust_type(et).to_string()
            }
        } else {
            type_map::scalar_rust_type(et).to_string()
        }
    } else {
        type_map::scalar_rust_type(et).to_string()
    };

    Ok((elem_type_str, fixed_len))
}

/// Find the key field in a struct.
fn find_key_field(obj: &ResolvedObject) -> Option<&ResolvedField> {
    obj.fields
        .iter()
        .find(|f| super::rust_table_gen::helpers::has_key_attribute(f))
}

/// Generate the Object API for a struct: owned `{Name}T` type with `pack`/`unpack`.
fn gen_object_api(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    index: usize,
    opts: &CodeGenOptions,
) -> Result<(), CodeGenError> {
    let obj = &schema.objects[index];
    let name = &obj.name;
    let current_ns = type_map::object_namespace(obj);
    let vis = type_visibility(obj.attributes.as_ref(), opts);
    let t_name = opts.object_names.of(name);

    // Pre-compute owned types for fields so we don't need Result inside closures
    let field_owned_types: Vec<String> = obj
        .fields
        .iter()
        .map(|field| {
            let bt = field.type_.base_type;
            struct_owned_field_type(schema, current_ns, field, bt, opts)
        })
        .collect::<Result<Vec<_>, CodeGenError>>()?;

    // Generate the owned struct definition
    let large_arrays: Vec<bool> = obj.fields.iter().map(is_large_array).collect();
    let has_large_array = large_arrays.contains(&true);
    let mut derives = vec!["Debug", "Clone", "PartialEq"];
    if !has_large_array {
        derives.push("Default");
    }
    if opts.rust_serialize {
        derives.push("::serde::Serialize");
        derives.push("::serde::Deserialize");
    }
    w.line(&format!("#[derive({})]", derives.join(", ")));
    w.block(&format!("{vis} struct {t_name}"), |w| {
        for (i, field) in obj.fields.iter().enumerate() {
            let fname = type_map::rust_field_name(&field.name);
            let owned_type = &field_owned_types[i];
            if opts.rust_serialize && large_arrays[i] {
                w.line(&format!(
                    "#[serde(with = \"{}\")]",
                    large_array_module(name)
                ));
            }
            w.line(&format!("pub {fname}: {owned_type},"));
        }
    });
    w.blank();

    if has_large_array {
        gen_default_with_large_arrays(w, obj, &t_name, &large_arrays);
        w.blank();
        if opts.rust_serialize {
            gen_large_array_serde(w, &large_array_module(name));
            w.blank();
        }
    }

    // Generate pack: {Name}T -> {Name}
    w.block(&format!("impl {t_name}"), |w| {
        w.block(&format!("pub fn pack(&self) -> {name}"), |w| {
            // Build argument list for the struct constructor
            let args: Vec<String> = obj
                .fields
                .iter()
                .map(|f| {
                    let fname = type_map::rust_field_name(&f.name);
                    let bt = f.type_.base_type;
                    if bt == BaseType::BASE_TYPE_STRUCT {
                        // Nested struct: pack and pass by reference
                        format!("&self.{fname}.pack()")
                    } else if bt == BaseType::BASE_TYPE_ARRAY {
                        let et = f.type_.element_type_or_none();
                        if et == BaseType::BASE_TYPE_STRUCT {
                            format!("&::flatbuffers::array_init(|i| self.{fname}[i].pack())")
                        } else {
                            format!("&self.{fname}")
                        }
                    } else {
                        format!("self.{fname}")
                    }
                })
                .collect();
            w.line(&format!("{name}::new({})", args.join(", ")));
        });
    });
    w.blank();

    // Generate unpack: {Name} -> {Name}T
    w.block(&format!("impl {name}"), |w| {
        w.block(&format!("pub fn unpack(&self) -> {t_name}"), |w| {
            w.line(&format!("{t_name} {{"));
            w.indent();
            for field in &obj.fields {
                let fname = type_map::rust_field_name(&field.name);
                let bt = field.type_.base_type;
                if bt == BaseType::BASE_TYPE_STRUCT {
                    w.line(&format!("{fname}: self.{fname}().unpack(),"));
                } else if bt == BaseType::BASE_TYPE_ARRAY {
                    let et = field.type_.element_type_or_none();
                    if et == BaseType::BASE_TYPE_STRUCT {
                        w.line(&format!(
                            "{fname}: {{ let {fname} = self.{fname}(); ::flatbuffers::array_init(|i| {fname}.get(i).unpack()) }},"
                        ));
                    } else {
                        w.line(&format!("{fname}: self.{fname}().into(),"));
                    }
                } else {
                    w.line(&format!("{fname}: self.{fname}(),"));
                }
            }
            w.dedent();
            w.line("}");
        });
    });
    Ok(())
}

/// Whether the standard library and serde implement no traits for the array
/// that `field` holds: they do up to 32 elements.
fn is_large_array(field: &ResolvedField) -> bool {
    field.type_.base_type == BaseType::BASE_TYPE_ARRAY
        && field.type_.fixed_length.is_some_and(|length| length > 32)
}

fn gen_default_with_large_arrays(
    w: &mut CodeWriter,
    obj: &ResolvedObject,
    t_name: &str,
    large_arrays: &[bool],
) {
    w.block(&format!("impl Default for {t_name}"), |w| {
        w.block("fn default() -> Self", |w| {
            w.block("Self", |w| {
                for (field, is_large) in obj.fields.iter().zip(large_arrays) {
                    let fname = type_map::rust_field_name(&field.name);
                    let value = if *is_large {
                        "::flatbuffers::array_init(|_| Default::default())"
                    } else {
                        "Default::default()"
                    };
                    w.line(&format!("{fname}: {value},"));
                }
            });
        });
    });
}

fn large_array_module(struct_name: &str) -> String {
    format!("{}_large_arrays", type_map::to_rust_snake_case(struct_name))
}

/// The functions for `#[serde(with)]`. They use the same format as serde does
/// for smaller arrays.
fn gen_large_array_serde(w: &mut CodeWriter, module: &str) {
    const FUNCTIONS: &str = "\
pub fn serialize<S, T, const N: usize>(items: &[T; N], serializer: S) -> Result<S::Ok, S::Error>
where S: ::serde::Serializer, T: ::serde::Serialize {
  use ::serde::ser::SerializeTuple;
  let mut tuple = serializer.serialize_tuple(N)?;
  for item in items {
    tuple.serialize_element(item)?;
  }
  tuple.end()
}

pub fn deserialize<'de, D, T, const N: usize>(deserializer: D) -> Result<[T; N], D::Error>
where D: ::serde::Deserializer<'de>, T: ::serde::Deserialize<'de> + Default {
  struct ArrayVisitor<T, const N: usize>(::core::marker::PhantomData<T>);
  impl<'de, T, const N: usize> ::serde::de::Visitor<'de> for ArrayVisitor<T, N>
  where T: ::serde::Deserialize<'de> + Default {
    type Value = [T; N];
    fn expecting(&self, formatter: &mut ::core::fmt::Formatter) -> ::core::fmt::Result {
      write!(formatter, \"an array of length {N}\")
    }
    fn visit_seq<A>(self, mut items: A) -> Result<Self::Value, A::Error>
    where A: ::serde::de::SeqAccess<'de> {
      let mut array: [T; N] = ::flatbuffers::array_init(|_| T::default());
      for (index, item) in array.iter_mut().enumerate() {
        *item = items
          .next_element()?
          .ok_or_else(|| ::serde::de::Error::invalid_length(index, &self))?;
      }
      Ok(array)
    }
  }
  deserializer.deserialize_tuple(N, ArrayVisitor(::core::marker::PhantomData))
}";
    w.block(&format!("mod {module}"), |w| {
        for line in FUNCTIONS.lines() {
            if line.is_empty() {
                w.blank();
            } else {
                w.line(line);
            }
        }
    });
}

/// Get the owned Rust type for a struct field in the Object API.
fn struct_owned_field_type(
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
    bt: BaseType,
    opts: &CodeGenOptions,
) -> Result<String, CodeGenError> {
    if bt == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field)?;
        let struct_name = type_map::resolve_object_name(schema, current_ns, idx);
        Ok(opts.object_names.of(&struct_name))
    } else if bt == BaseType::BASE_TYPE_ARRAY {
        let (element_type, fixed_len) = array_element_info(schema, current_ns, field)?;
        let owned_element_type = if field.type_.element_type_or_none() == BaseType::BASE_TYPE_STRUCT
        {
            opts.object_names.of(&element_type)
        } else {
            element_type
        };
        Ok(format!("[{owned_element_type}; {fixed_len}]"))
    } else if type_map::is_scalar(bt) {
        // Check for enum-typed field
        if has_type_index(field) {
            let enum_idx = field_type_index(field)?;
            Ok(type_map::resolve_enum_name(schema, current_ns, enum_idx))
        } else {
            Ok(type_map::scalar_rust_type(bt).to_string())
        }
    } else {
        Ok(type_map::scalar_rust_type(bt).to_string())
    }
}

/// Generate key comparison methods for a struct.
fn gen_struct_key_methods(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    current_ns: &str,
    field: &ResolvedField,
    struct_name: &str,
) -> Result<(), CodeGenError> {
    let fname = &field.name;
    let accessor = type_map::rust_field_name(fname);
    let rust_type = field_rust_type(schema, current_ns, field)?;

    w.line("#[inline]");
    w.block(
        &format!("pub fn key_compare_less_than(&self, o: &{struct_name}) -> bool"),
        |w| {
            w.line(&format!("self.{accessor}() < o.{accessor}()"));
        },
    );
    w.blank();

    w.line("#[inline]");
    w.block(
        &format!("pub fn key_compare_with_value(&self, val: {rust_type}) -> ::core::cmp::Ordering"),
        |w| {
            w.line(&format!("let key = self.{accessor}();"));
            w.line("key.cmp(&val)");
        },
    );
    Ok(())
}
