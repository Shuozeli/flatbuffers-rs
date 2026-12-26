use crate::schema::resolved::{ResolvedField, ResolvedObject, ResolvedSchema};
use crate::schema::BaseType;

use crate::codegen::code_writer::CodeWriter;
use crate::codegen::ts_names::{self, Sym};
use crate::codegen::ts_type_map;
use crate::codegen::type_map;
use crate::codegen::{field_id, field_type_index, obj_byte_size};

use super::helpers;

pub(super) fn gen_get_root_as(w: &mut CodeWriter, name: &str, method: &str) {
    w.block(
        &format!(
            "static getRootAs{method}(bb:flatbuffers.ByteBuffer, obj?:{name}):{name}"
        ),
        |w| {
            w.line(&format!(
                "return (obj || new {name}()).__init(bb.readInt32(bb.position()) + bb.position(), bb);"
            ));
        },
    );
}

pub(super) fn gen_get_size_prefixed_root_as(w: &mut CodeWriter, name: &str, method: &str) {
    w.block(
        &format!(
            "static getSizePrefixedRootAs{method}(bb:flatbuffers.ByteBuffer, obj?:{name}):{name}"
        ),
        |w| {
            w.line("bb.setPosition(bb.position() + flatbuffers.SIZE_PREFIX_LENGTH);");
            w.line(&format!(
                "return (obj || new {name}()).__init(bb.readInt32(bb.position()) + bb.position(), bb);"
            ));
        },
    );
}

/// Generate a field accessor.
pub(super) fn gen_field_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    _obj: &ResolvedObject,
    field: &ResolvedField,
) {
    let fname = ts_type_map::escape_ts_keyword(&ts_type_map::to_camel_case(&field.name));
    let bt = field.type_.base_type;
    let slot = field_id(field).unwrap();
    let vt_offset = 4 + 2 * slot;

    match bt {
        BaseType::BASE_TYPE_BOOL => {
            gen_scalar_accessor(w, &fname, bt, field, vt_offset, schema);
        }
        bt if type_map::is_scalar(bt) => {
            // Check for enum type
            if type_map::has_type_index(field) {
                gen_enum_accessor(w, schema, &fname, bt, field, vt_offset);
            } else {
                gen_scalar_accessor(w, &fname, bt, field, vt_offset, schema);
            }
        }
        BaseType::BASE_TYPE_STRING => {
            gen_string_accessor(w, &fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_STRUCT => {
            gen_struct_accessor(w, schema, &fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_TABLE => {
            gen_table_accessor(w, schema, &fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_UNION => {
            gen_union_accessor(w, schema, &fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_VECTOR => {
            gen_vector_accessor(w, schema, &fname, field, vt_offset);
        }
        _ => {
            // Unknown type, skip
        }
    }
}

fn gen_scalar_accessor(
    w: &mut CodeWriter,
    fname: &str,
    bt: BaseType,
    field: &ResolvedField,
    vt_offset: u32,
    schema: &ResolvedSchema,
) {
    let ts_type = ts_type_map::scalar_ts_type(bt);
    let read_method = ts_type_map::bb_read_method(bt);
    let is_optional = field.is_optional;

    let default_val = if is_optional {
        ts_names::missing().to_string()
    } else {
        helpers::scalar_default_value(field, bt, schema)
    };

    let return_type = if is_optional {
        format!("{ts_type}|{default_val}")
    } else {
        ts_type.to_string()
    };

    let value_expr = if bt == BaseType::BASE_TYPE_BOOL {
        format!("!!this.bb!.{read_method}(this.bb_pos + offset)")
    } else {
        format!("this.bb!.{read_method}(this.bb_pos + offset)")
    };

    w.block(&format!("{fname}():{return_type}"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line(&format!("return offset ? {value_expr} : {default_val};"));
    });
}

fn gen_enum_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    bt: BaseType,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let enum_name = ts_names::scalar_type(schema, field, bt);
    let read_method = ts_type_map::bb_read_method(bt);

    let (return_type, default_val) = if field.is_optional {
        let null = ts_names::missing();
        (format!("{enum_name}|{null}"), null.to_string())
    } else {
        let default = helpers::scalar_default_value(field, bt, schema);
        (enum_name, default)
    };

    w.block(&format!("{fname}():{return_type}"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line(&format!(
            "return offset ? this.bb!.{read_method}(this.bb_pos + offset) : {default_val};"
        ));
    });
}

fn gen_string_accessor(w: &mut CodeWriter, fname: &str, field: &ResolvedField, vt_offset: u32) {
    let null = ts_names::missing();
    // A string that has a default is never missing.
    let (or_missing, default) = match &field.default_string {
        Some(default) => (String::new(), ts_type_map::string_literal(default)),
        None => (format!("|{null}"), null.to_string()),
    };
    w.line(&format!("{fname}():string{or_missing}"));
    w.line(&format!(
        "{fname}(optionalEncoding:flatbuffers.Encoding):string|Uint8Array{or_missing}"
    ));
    w.block(
        &format!("{fname}(optionalEncoding?:any):string|Uint8Array{or_missing}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? this.bb!.__string(this.bb_pos + offset, optionalEncoding) : {default};"
            ));
        },
    );
}

fn gen_struct_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let idx = field_type_index(field).unwrap();
    let struct_name = ts_names::sym(schema, Sym::Obj(idx));
    let null = ts_names::missing();

    w.block(
        &format!("{fname}(obj?:{struct_name}):{struct_name}|{null}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? (obj || new {struct_name}()).__init(this.bb_pos + offset, this.bb!) : {null};"
            ));
        },
    );
}

fn gen_table_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let idx = field_type_index(field).unwrap();
    let table_name = ts_names::sym(schema, Sym::Obj(idx));
    let null = ts_names::missing();

    w.block(
        &format!("{fname}(obj?:{table_name}):{table_name}|{null}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? (obj || new {table_name}()).__init(this.bb!.__indirect(this.bb_pos + offset), this.bb!) : {null};"
            ));
        },
    );
}

fn gen_union_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    // Check if the union has string variants - use __union_with_string in that case
    let has_string = field
        .type_
        .index
        .and_then(|idx| {
            if idx >= 0 {
                Some(&schema.enums[idx as usize])
            } else {
                None
            }
        })
        .map(|enum_def| {
            enum_def.values.iter().any(|val| {
                val.name != "NONE"
                    && val
                        .union_type
                        .as_ref()
                        .map(|t| t.base_type)
                        .unwrap_or(BaseType::BASE_TYPE_NONE)
                        == BaseType::BASE_TYPE_STRING
            })
        })
        .unwrap_or(false);

    gen_union_accessor_body(w, fname, "", "this.bb_pos + offset", has_string, vt_offset);
}

/// Structural constraint satisfied by every generated table class. The
/// runtime's `flatbuffers.Table` requires a non-null `bb`, which generated
/// classes (`bb: ByteBuffer|null`) do not satisfy under `strict`.
fn union_member_bound() -> String {
    let null = ts_names::missing();
    format!("{{bb: flatbuffers.ByteBuffer|{null}, bb_pos: number}}")
}

/// Emit a typed union accessor: callers pass a fresh member instance and get
/// the same type back; string-capable unions add a `string` overload.
fn gen_union_accessor_body(
    w: &mut CodeWriter,
    fname: &str,
    index_param: &str,
    position: &str,
    has_string: bool,
    vt_offset: u32,
) {
    let bound = union_member_bound();
    let null = ts_names::missing();
    let body = |w: &mut CodeWriter, call: &str| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line(&format!("return offset ? {call} : {null};"));
    };
    if has_string {
        w.line(&format!("{fname}({index_param}obj:string):string|{null};"));
        w.line(&format!(
            "{fname}<T extends {bound}>({index_param}obj:T):T|{null};"
        ));
        w.block(
            &format!("{fname}({index_param}obj:{bound}|string):{bound}|string|{null}"),
            |w| {
                body(
                    w,
                    &format!(
                        "this.bb!.__union_with_string(obj as flatbuffers.Table|string, {position})"
                    ),
                )
            },
        );
    } else {
        w.block(
            &format!("{fname}<T extends {bound}>({index_param}obj:T):T|{null}"),
            |w| {
                body(
                    w,
                    &format!("this.bb!.__union(obj as flatbuffers.Table, {position}) as T"),
                )
            },
        );
    }
}

fn gen_vector_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let et = field.type_.element_type_or_none();

    match et {
        et if type_map::is_scalar(et) => {
            gen_scalar_vector_accessor(w, schema, fname, field, et, vt_offset);
        }
        BaseType::BASE_TYPE_STRING => {
            gen_string_vector_accessor(w, fname, vt_offset);
        }
        BaseType::BASE_TYPE_TABLE => {
            gen_table_vector_accessor(w, schema, fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_STRUCT => {
            gen_struct_vector_accessor(w, schema, fname, field, vt_offset);
        }
        BaseType::BASE_TYPE_UNION => {
            gen_union_vector_accessor(w, schema, fname, field, vt_offset);
        }
        _ => {}
    }

    // Length accessor
    w.blank();
    w.block(&format!("{fname}Length():number"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line("return offset ? this.bb!.__vector_len(this.bb_pos + offset) : 0;");
    });
}

fn gen_scalar_vector_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    et: BaseType,
    vt_offset: u32,
) {
    let return_type = ts_names::scalar_type(schema, field, et);
    let read_method = ts_type_map::bb_read_method(et);
    let elem_size = et.scalar_byte_size();
    let null = ts_names::missing();

    // Element accessor
    let (read_prefix, default_val) = match et {
        BaseType::BASE_TYPE_BOOL => ("!!", "false".to_string()),
        BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => ("", "BigInt(0)".to_string()),
        _ if type_map::has_type_index(field) => ("", ts_names::enum_literal(schema, field, et, 0)),
        _ => ("", "0".to_string()),
    };

    w.block(&format!("{fname}(index: number):{return_type}|{null}"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line(&format!(
            "return offset ? {read_prefix}this.bb!.{read_method}(this.bb!.__vector(this.bb_pos + offset) + index * {elem_size}) : {default_val};"
        ));
    });

    // Typed array accessor
    let array_name = ts_type_map::typed_array_name(et);
    w.blank();
    let (or_missing, default) = match field.default_string {
        Some(_) => (String::new(), format!("new {array_name}()")),
        None => (format!("|{null}"), null.to_string()),
    };
    w.block(&format!("{fname}Array():{array_name}{or_missing}"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.line(&format!(
            "return offset ? new {array_name}(this.bb!.bytes().buffer, this.bb!.bytes().byteOffset + this.bb!.__vector(this.bb_pos + offset), this.bb!.__vector_len(this.bb_pos + offset)) : {default};"
        ));
    });
}

fn gen_string_vector_accessor(w: &mut CodeWriter, fname: &str, vt_offset: u32) {
    let null = ts_names::missing();
    w.line(&format!("{fname}(index: number):string"));
    w.line(&format!(
        "{fname}(index: number, optionalEncoding:flatbuffers.Encoding):string|Uint8Array"
    ));
    w.block(
        &format!("{fname}(index: number, optionalEncoding?:any):string|Uint8Array|{null}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? this.bb!.__string(this.bb!.__vector(this.bb_pos + offset) + index * 4, optionalEncoding) : {null};"
            ));
        },
    );
}

fn gen_table_vector_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let idx = field_type_index(field).unwrap();
    let table_name = ts_names::sym(schema, Sym::Obj(idx));
    let null = ts_names::missing();

    w.block(
        &format!("{fname}(index: number, obj?:{table_name}):{table_name}|{null}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? (obj || new {table_name}()).__init(this.bb!.__indirect(this.bb!.__vector(this.bb_pos + offset) + index * 4), this.bb!) : {null};"
            ));
        },
    );
}

fn gen_struct_vector_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let idx = field_type_index(field).unwrap();
    let struct_name = ts_names::sym(schema, Sym::Obj(idx));
    let null = ts_names::missing();
    let struct_size = obj_byte_size(&schema.objects[idx]).unwrap();

    w.block(
        &format!("{fname}(index: number, obj?:{struct_name}):{struct_name}|{null}"),
        |w| {
            w.line(&format!(
                "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
            ));
            w.line(&format!(
                "return offset ? (obj || new {struct_name}()).__init(this.bb!.__vector(this.bb_pos + offset) + index * {struct_size}, this.bb!) : {null};"
            ));
        },
    );
}

fn gen_union_vector_accessor(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    fname: &str,
    field: &ResolvedField,
    vt_offset: u32,
) {
    let has_string = field
        .type_
        .index
        .and_then(|idx| schema.enums.get(idx as usize))
        .map(|enum_def| {
            enum_def.values.iter().any(|variant| {
                variant
                    .union_type
                    .as_ref()
                    .map(|ty| ty.base_type == BaseType::BASE_TYPE_STRING)
                    .unwrap_or(false)
            })
        })
        .unwrap_or(false);
    gen_union_accessor_body(
        w,
        fname,
        "index: number, ",
        "this.bb!.__vector(this.bb_pos + offset) + index * 4",
        has_string,
        vt_offset,
    );
}

/// Generate field mutator for scalar table fields.
pub(super) fn gen_field_mutator(
    w: &mut CodeWriter,
    schema: &ResolvedSchema,
    field: &ResolvedField,
) {
    let pascal = ts_type_map::escape_ts_keyword(&ts_type_map::to_pascal_case(&field.name));
    let bt = field.type_.base_type;
    let slot = field_id(field).unwrap();
    let vt_offset = 4 + 2 * slot;

    let ts_type = helpers::scalar_field_ts_type(schema, field, bt);
    let write_method = ts_type_map::bb_write_method(bt);

    let value_expr = if bt == BaseType::BASE_TYPE_BOOL {
        "+value"
    } else {
        "value"
    };

    w.block(&format!("mutate{pascal}(value:{ts_type}):boolean"), |w| {
        w.line(&format!(
            "const offset = this.bb!.__offset(this.bb_pos, {vt_offset});"
        ));
        w.blank();
        w.line("if (offset === 0) {");
        w.indent();
        w.line("return false;");
        w.dedent();
        w.line("}");
        w.blank();
        w.line(&format!(
            "this.bb!.{write_method}(this.bb_pos + offset, {value_expr});"
        ));
        w.line("return true;");
    });
}
