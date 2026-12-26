use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::BaseType;

use super::ts_names::{self, Sym};
use super::ts_type_map;
use super::type_map;
use super::{field_offset, field_type_index, obj_byte_size, obj_min_align, type_index};
use crate::codegen::code_writer::CodeWriter;

/// Generate TypeScript code for the struct at `schema.objects[index]`.
pub fn generate(w: &mut CodeWriter, schema: &ResolvedSchema, index: usize, gen_object_api: bool) {
    let obj = &schema.objects[index];
    let name = &ts_names::type_name(&obj.name);
    let byte_size = obj_byte_size(obj).unwrap();
    let fqn = ts_type_map::build_fqn(obj);

    // Accessor class
    let implements = if gen_object_api {
        {
            let object = ts_names::object_type(name);
            format!(" implements flatbuffers.IUnpackableObject<{object}>")
        }
    } else {
        String::new()
    };

    // Documentation
    ts_type_map::gen_doc_comment(w, obj.documentation.as_ref());

    w.block(&format!("export class {name}{implements}"), |w| {
        // bb and bb_pos properties
        let null = ts_names::missing();
        w.line(&format!("bb: flatbuffers.ByteBuffer|{null} = {null};"));
        w.line("bb_pos = 0;");
        w.blank();

        // __init
        w.block(
            &format!("__init(i:number, bb:flatbuffers.ByteBuffer):{name}"),
            |w| {
                w.line("this.bb_pos = i;");
                w.line("this.bb = bb;");
                w.line("return this;");
            },
        );
        w.blank();

        // getFullyQualifiedName
        w.block(&format!("static getFullyQualifiedName(): \"{fqn}\""), |w| {
            w.line(&format!("return '{fqn}';"));
        });
        w.blank();

        // Field accessors
        for field in &obj.fields {
            ts_type_map::gen_doc_comment(w, field.documentation.as_ref());
            gen_field_accessor(w, schema, field);
            w.blank();
        }

        // Field mutators (skip struct and array fields)
        for field in &obj.fields {
            let bt = field.type_.base_type;
            if bt == BaseType::BASE_TYPE_STRUCT || bt == BaseType::BASE_TYPE_ARRAY {
                continue;
            }
            gen_field_mutator(w, schema, field);
            w.blank();
        }

        // static sizeOf
        w.block("static sizeOf():number", |w| {
            w.line(&format!("return {byte_size};"));
        });
        w.blank();

        // static createXxx
        gen_static_create(w, schema, obj, gen_object_api);

        // unpack / unpackTo (Object API)
        if gen_object_api {
            w.blank();
            gen_unpack(w, schema, obj, name);
            w.blank();
            gen_unpack_to(w, schema, obj, name);
        }
    });

    // Object API T class
    if gen_object_api {
        w.blank();
        gen_object_api_class(w, schema, obj, name);
    }
}

/// Generate a field accessor for a struct.
fn gen_field_accessor(w: &mut CodeWriter, schema: &ResolvedSchema, field: &ResolvedField) {
    let fname = field_name(field);
    let offset = field_offset(field).unwrap();
    let bt = field.type_.base_type;
    let null = ts_names::missing();

    if bt == BaseType::BASE_TYPE_ARRAY {
        gen_array_accessor(w, schema, &fname, field, offset);
        return;
    }

    if bt == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        let struct_name = ts_names::sym(schema, Sym::Obj(idx));
        w.block(
            &format!("{fname}(obj?:{struct_name}):{struct_name}|{null}"),
            |w| {
                w.line(&format!(
                    "return (obj || new {struct_name}()).__init(this.bb_pos + {offset}, this.bb!);"
                ));
            },
        );
        return;
    }

    let ts_type = field_ts_type(schema, field, bt);
    let read_method = ts_type_map::bb_read_method(bt);

    if bt == BaseType::BASE_TYPE_BOOL {
        w.block(&format!("{fname}():{ts_type}"), |w| {
            w.line(&format!(
                "return !!this.bb!.{read_method}(this.bb_pos + {offset});"
            ));
        });
    } else {
        w.block(&format!("{fname}():{ts_type}"), |w| {
            w.line(&format!(
                "return this.bb!.{read_method}(this.bb_pos + {offset});"
            ));
        });
    }
}

/// Generate an index-based accessor for a fixed-length array field.
fn gen_array_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    offset: usize,
) {
    let (et, _fixed_len, elem_size) = array_element_info(schema, field);
    let null = ts_names::missing();

    if et == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        let struct_name = ts_names::sym(schema, Sym::Obj(idx));
        let struct_size = obj_byte_size(&schema.objects[idx]).unwrap();

        w.block(
            &format!("{fname}(index: number, obj?:{struct_name}):{struct_name}|{null}"),
            |w| {
                w.line(&format!(
                    "return (obj || new {struct_name}()).__init(this.bb_pos + {offset} + index * {struct_size}, this.bb!);"
                ));
            },
        );
    } else {
        let ts_type = array_elem_ts_type(schema, field, et);
        let read_method = ts_type_map::bb_read_method(et);

        if et == BaseType::BASE_TYPE_BOOL {
            w.block(&format!("{fname}(index: number):{ts_type}|{null}"), |w| {
                w.line(&format!(
                    "return !!this.bb!.{read_method}(this.bb_pos + {offset} + index * {elem_size});"
                ));
            });
        } else {
            w.block(&format!("{fname}(index: number):{ts_type}|{null}"), |w| {
                w.line(&format!(
                    "return this.bb!.{read_method}(this.bb_pos + {offset} + index * {elem_size});"
                ));
            });
        }
    }
}

/// Generate a field mutator for a struct.
fn gen_field_mutator(w: &mut CodeWriter, schema: &ResolvedSchema, field: &ResolvedField) {
    let offset = field_offset(field).unwrap();
    let bt = field.type_.base_type;

    // Struct and array fields don't get simple mutators
    if bt == BaseType::BASE_TYPE_STRUCT || bt == BaseType::BASE_TYPE_ARRAY {
        return;
    }

    let ts_type = field_ts_type(schema, field, bt);
    let write_method = ts_type_map::bb_write_method(bt);
    let pascal = ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));

    if bt == BaseType::BASE_TYPE_BOOL {
        w.block(&format!("mutate{pascal}(value:{ts_type}):boolean"), |w| {
            w.line(&format!(
                "this.bb!.{write_method}(this.bb_pos + {offset}, +value);"
            ));
            w.line("return true;");
        });
    } else {
        w.block(&format!("mutate{pascal}(value:{ts_type}):boolean"), |w| {
            w.line(&format!(
                "this.bb!.{write_method}(this.bb_pos + {offset}, value);"
            ));
            w.line("return true;");
        });
    }
}

/// A scalar or an array that a struct holds, directly or in a nested struct.
struct StructMember<'a> {
    /// The fields that lead to it; the last one is the member.
    path: Vec<&'a ResolvedField>,
}

impl<'a> StructMember<'a> {
    fn all(schema: &'a ResolvedSchema, obj: &'a ResolvedObject) -> Vec<Self> {
        let mut members = Vec::new();
        for field in &obj.fields {
            if field.type_.base_type != BaseType::BASE_TYPE_STRUCT {
                members.push(Self { path: vec![field] });
                continue;
            }
            let nested = &schema.objects[field_type_index(field).unwrap()];
            for mut member in Self::all(schema, nested) {
                member.path.insert(0, field);
                members.push(member);
            }
        }
        members
    }

    fn field(&self) -> &'a ResolvedField {
        self.path[self.path.len() - 1]
    }

    /// The parameter of the create function, such as `pos_x`.
    fn parameter(&self) -> String {
        let names: Vec<_> = self.path.iter().map(|f| field_name(f)).collect();
        names.join("_")
    }

    /// Its value in an object, given with its accessor such as `item?.`,
    /// whose fields may be null or missing.
    fn value_or_default(&self, schema: &ResolvedSchema, object: &str) -> String {
        let names: Vec<_> = self.path.iter().map(|f| field_name(f)).collect();
        let field = self.field();
        let default = match field.type_.base_type {
            BaseType::BASE_TYPE_ARRAY => ts_names::missing().to_string(),
            bt => field_default_ts(schema, field, bt),
        };
        format!("({object}{} ?? {default})", names.join("?."))
    }
}

fn field_name(field: &ResolvedField) -> String {
    ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name))
}

/// Generate static createXxx method. A nested struct is given by its members,
/// since it is written inside of its parent.
fn gen_static_create(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    gen_object_api: bool,
) {
    let mut params = vec!["builder:flatbuffers.Builder".to_string()];
    for member in StructMember::all(schema, obj) {
        let field = member.field();
        let ts_type = match field.type_.base_type {
            BaseType::BASE_TYPE_ARRAY => create_param_array_type(schema, field, gen_object_api),
            bt => field_ts_type(schema, field, bt),
        };
        params.push(format!("{}:{ts_type}", member.parameter()));
    }

    w.block(
        &format!(
            "static create{}({}):flatbuffers.Offset",
            obj.name,
            params.join(", ")
        ),
        |w| {
            gen_struct_write(w, schema, obj, "", gen_object_api);
            w.line("return builder.offset();");
        },
    );
}

/// Write a struct whose members are in variables that start with `prefix`.
fn gen_struct_write(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    prefix: &str,
    gen_object_api: bool,
) {
    let byte_size = obj_byte_size(obj).unwrap();
    let min_align = obj_min_align(obj).unwrap();
    w.line(&format!("builder.prep({min_align}, {byte_size});"));

    // Fields are written in reverse order (FlatBuffers convention).
    for field in obj.fields.iter().rev() {
        let variable = format!("{prefix}{}", field_name(field));
        let padding = field.padding.unwrap_or(0);
        if padding > 0 {
            w.line(&format!("builder.pad({padding});"));
        }
        match field.type_.base_type {
            BaseType::BASE_TYPE_ARRAY => {
                gen_array_field_write(w, schema, field, &variable, gen_object_api)
            }
            BaseType::BASE_TYPE_STRUCT => {
                let nested = &schema.objects[field_type_index(field).unwrap()];
                gen_struct_write(w, schema, nested, &format!("{variable}_"), gen_object_api);
            }
            bt => {
                let write_method = ts_type_map::builder_write_method(bt);
                let sign = if bt == BaseType::BASE_TYPE_BOOL {
                    "+"
                } else {
                    ""
                };
                w.line(&format!("builder.{write_method}({sign}{variable});"));
            }
        }
    }
}

/// Generate the write loop for a fixed-length array in createXxx.
fn gen_array_field_write(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    field: &ResolvedField,
    fname: &str,
    gen_object_api: bool,
) {
    let (et, fixed_len, _elem_size) = array_element_info(schema, field);
    let max_idx = fixed_len - 1;

    if et == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        let element = &schema.objects[idx];

        w.block(&format!("for (let i = {max_idx}; i >= 0; --i)"), |w| {
            w.line(&format!("const item = {fname}?.[i];"));
            if gen_object_api {
                let t_name = ts_names::sym(schema, Sym::ObjT(idx));
                w.block(&format!("if (item instanceof {t_name})"), |w| {
                    w.line("item.pack(builder);");
                    w.line("continue;");
                });
            }
            let class = ts_names::sym(schema, Sym::Obj(idx));
            let mut args = vec!["builder".to_string()];
            args.extend(
                StructMember::all(schema, element)
                    .iter()
                    .map(|member| member.value_or_default(schema, "item?.")),
            );
            w.line(&format!(
                "{class}.create{}({});",
                element.name,
                args.join(", ")
            ));
        });
    } else {
        // Scalar/enum array
        let write_method = ts_type_map::builder_write_method(et);
        let default_val = if et == BaseType::BASE_TYPE_LONG || et == BaseType::BASE_TYPE_U_LONG {
            "BigInt(0)"
        } else {
            "0"
        };
        let value = format!("{fname}?.[i] ?? {default_val}");
        let value = if et == BaseType::BASE_TYPE_BOOL {
            format!("+({value})")
        } else {
            value
        };

        w.block(&format!("for (let i = {max_idx}; i >= 0; --i)"), |w| {
            w.line(&format!("builder.{write_method}({value});"));
        });
    }
}

/// Generate unpack() method.
fn gen_unpack(w: &mut CodeWriter, schema: &ResolvedSchema, obj: &ResolvedObject, name: &str) {
    let object = ts_names::object_type(name);
    w.block(&format!("unpack():{object}"), |w| {
        let args: Vec<String> = obj
            .fields
            .iter()
            .map(|f| unpack_struct_field_expr(schema, f))
            .collect();

        w.line(&format!("return new {object}("));
        w.indent();
        for (i, arg) in args.iter().enumerate() {
            let comma = if i < args.len() - 1 { "," } else { "" };
            w.line(&format!("{arg}{comma}"));
        }
        w.dedent();
        w.line(");");
    });
}

/// Generate unpackTo() method.
fn gen_unpack_to(w: &mut CodeWriter, schema: &ResolvedSchema, obj: &ResolvedObject, name: &str) {
    let object = ts_names::object_type(name);
    w.block(&format!("unpackTo(_o:{object}):void"), |w| {
        for field in &obj.fields {
            let fname = field_name(field);
            let expr = unpack_struct_field_expr(schema, field);
            w.line(&format!("_o.{fname} = {expr};"));
        }
    });
}

/// Generate the Object API T class for a struct.
fn gen_object_api_class(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    obj: &ResolvedObject,
    name: &str,
) {
    let t_name = ts_names::object_type(name);

    w.block(
        &format!("export class {t_name} implements flatbuffers.IGeneratedObject"),
        |w| {
            // Constructor with all fields + defaults
            let ctor_params: Vec<String> = obj
                .fields
                .iter()
                .map(|f| {
                    let fname = field_name(f);
                    let bt = f.type_.base_type;
                    let (ts_type, default) = object_api_field_type_and_default(schema, f, bt);
                    format!("public {fname}:{ts_type} = {default}")
                })
                .collect();

            if ctor_params.is_empty() {
                w.line("constructor() {}");
            } else {
                w.line("constructor(");
                w.indent();
                for (i, param) in ctor_params.iter().enumerate() {
                    let comma = if i < ctor_params.len() - 1 { "," } else { "" };
                    w.line(&format!("{param}{comma}"));
                }
                w.dedent();
                w.line(") {}");
            }
            w.blank();

            // pack method
            w.block(
                "pack(builder:flatbuffers.Builder):flatbuffers.Offset",
                |w| {
                    let mut args = vec!["builder".to_string()];
                    for member in StructMember::all(schema, obj) {
                        // The fields of this object itself are always there.
                        args.push(match member.path.as_slice() {
                            [field] => format!("this.{}", field_name(field)),
                            _ => member.value_or_default(schema, "this."),
                        });
                    }
                    w.line(&format!(
                        "return {name}.create{}({});",
                        obj.name,
                        args.join(", ")
                    ));
                },
            );
        },
    );
}

/// Get TypeScript type and default value for a struct's Object API field.
fn object_api_field_type_and_default(
    schema: &ResolvedSchema,
    field: &ResolvedField,
    bt: BaseType,
) -> (String, String) {
    if bt == BaseType::BASE_TYPE_ARRAY {
        let (et, _fixed_len, _elem_size) = array_element_info(schema, field);
        if et == BaseType::BASE_TYPE_STRUCT {
            let idx = field_type_index(field).unwrap();
            let t_name = ts_names::sym(schema, Sym::ObjT(idx));
            (format!("({t_name})[]"), "[]".to_string())
        } else {
            let ts_type = array_elem_ts_type(schema, field, et);
            (format!("({ts_type})[]"), "[]".to_string())
        }
    } else if bt == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        let t_name = ts_names::sym(schema, Sym::ObjT(idx));
        let null = ts_names::missing();
        (format!("{t_name}|{null}"), null.to_string())
    } else {
        let ts_type = field_ts_type(schema, field, bt);
        let default = field_default_ts(schema, field, bt);
        (ts_type, default)
    }
}

/// Get the TypeScript type for a struct field.
fn field_ts_type(schema: &ResolvedSchema, field: &ResolvedField, bt: BaseType) -> String {
    if bt == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        return ts_names::sym(schema, Sym::Obj(idx));
    }

    ts_names::scalar_type(schema, field, bt)
}

/// Get the TypeScript default value string for a struct field.
fn field_default_ts(schema: &ResolvedSchema, field: &ResolvedField, bt: BaseType) -> String {
    match bt {
        BaseType::BASE_TYPE_BOOL => "false".to_string(),
        BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => "BigInt('0')".to_string(),
        BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE => "0.0".to_string(),
        _ if type_map::has_type_index(field) => ts_names::enum_literal(schema, field, bt, 0),
        _ => "0".to_string(),
    }
}

/// Extract array element info: (element_base_type, fixed_length, element_size_in_bytes).
///
/// # Panics
///
/// Panics if `fixed_length` is `None`. The analyzer guarantees that array
/// fields always have `fixed_length` set, so this is unreachable after
/// successful analysis.
fn array_element_info(schema: &ResolvedSchema, field: &ResolvedField) -> (BaseType, usize, usize) {
    let ty = &field.type_;
    let et = ty.element_type.unwrap_or(BaseType::BASE_TYPE_NONE);
    let fixed_len = ty
        .fixed_length
        .expect("BUG: array field has no fixed_length") as usize;

    let elem_size = if et == BaseType::BASE_TYPE_STRUCT {
        let idx = type_index(ty, "array element struct lookup").unwrap();
        obj_byte_size(&schema.objects[idx]).unwrap()
    } else {
        et.scalar_byte_size()
    };

    (et, fixed_len, elem_size)
}

/// Get the TS type name for an array element.
fn array_elem_ts_type(schema: &ResolvedSchema, field: &ResolvedField, et: BaseType) -> String {
    ts_names::scalar_type(schema, field, et)
}

/// Get the parameter type for an array field in createXxx.
fn create_param_array_type(
    schema: &ResolvedSchema,
    field: &ResolvedField,
    gen_object_api: bool,
) -> String {
    let (et, _fixed_len, _elem_size) = array_element_info(schema, field);
    let null = ts_names::missing();
    if et == BaseType::BASE_TYPE_STRUCT && !gen_object_api {
        format!("any[]|{null}")
    } else if et == BaseType::BASE_TYPE_STRUCT {
        let idx = field_type_index(field).unwrap();
        let t_name = ts_names::sym(schema, Sym::ObjT(idx));
        format!("(any|{t_name})[]|{null}")
    } else {
        let ts_type = array_elem_ts_type(schema, field, et);
        format!("{ts_type}[]|{null}")
    }
}

/// Generate the unpack expression for a struct field.
fn unpack_struct_field_expr(schema: &ResolvedSchema, field: &ResolvedField) -> String {
    let fname = field_name(field);
    let bt = field.type_.base_type;

    if bt == BaseType::BASE_TYPE_ARRAY {
        let (et, fixed_len, _elem_size) = array_element_info(schema, field);
        let accessor = ts_names::list_accessor(&fname);
        if et == BaseType::BASE_TYPE_STRUCT {
            let idx = field_type_index(field).unwrap();
            let struct_name = ts_names::sym(schema, Sym::Obj(idx));
            let t_name = ts_names::sym(schema, Sym::ObjT(idx));
            format!("this.bb!.createObjList<{struct_name}, {t_name}>({accessor}, {fixed_len})")
        } else {
            let ts_type = array_elem_ts_type(schema, field, et);
            format!("this.bb!.createScalarList<{ts_type}>({accessor}, {fixed_len})")
        }
    } else if bt == BaseType::BASE_TYPE_STRUCT {
        let null = ts_names::missing();
        format!("(this.{fname}() !== {null} ? this.{fname}()!.unpack() : {null})")
    } else {
        format!("this.{fname}()")
    }
}
