//! What upstream's two Kotlin generators, `idl_gen_kotlin.cpp` and
//! `idl_gen_kotlin_kmp.cpp`, have in common.

use super::base::{gen_comment, CommentConfig, FloatConstants};
use super::model::{BaseType, EnumDef, Idl, StructDef};
use super::namer::IdlNamer;
use super::writer::TemplateWriter;
use crate::codegen::CodeGenError;

pub(super) const KEYWORDS: &[&str] = &[
    "package",
    "as",
    "typealias",
    "class",
    "this",
    "super",
    "val",
    "var",
    "fun",
    "for",
    "null",
    "true",
    "false",
    "is",
    "in",
    "throw",
    "return",
    "break",
    "continue",
    "object",
    "if",
    "try",
    "else",
    "while",
    "do",
    "when",
    "interface",
    "typeof",
    "Any",
    "Character",
];

pub(super) const FLOATS: FloatConstants = FloatConstants::Typed {
    double_prefix: "Double.",
    single_prefix: "Float.",
    nan: "NaN",
    pos_inf: "POSITIVE_INFINITY",
    neg_inf: "NEGATIVE_INFINITY",
};

const COMMENT: CommentConfig = CommentConfig {
    first_line: Some("/**"),
    content_line_prefix: " *",
    last_line: Some(" */"),
};

pub(super) type Body<'b> = &'b dyn Fn(&mut TemplateWriter) -> Result<(), CodeGenError>;

/// Average distance between enum values from which on there is no table of
/// their names.
const MAX_SPARSENESS: u64 = 5;

pub(super) fn has_name_table(def: &EnumDef) -> bool {
    match u64::try_from(def.vals.len()) {
        Ok(count) if count > 0 => def.full_distance() / count < MAX_SPARSENESS,
        _ => false,
    }
}

/// The names of the values, with `""` for the numbers between them.
pub(super) fn name_table(def: &EnumDef) -> String {
    let mut names = Vec::new();
    let mut previous = def.vals.first();
    for val in def.distinct_vals() {
        let distance = previous.map_or(0, |previous| def.distance(previous, val));
        names.extend((1..distance).map(|_| "\"\"".to_string()));
        names.push(format!("\"{}\"", val.name));
        previous = Some(val);
    }
    format!("arrayOf({})", names.join(", "))
}

pub(super) fn comment(w: &mut TemplateWriter, lines: &[String]) {
    let mut text = String::new();
    gen_comment(lines, &mut text, &COMMENT, "");
    for line in text.lines() {
        add_text(w, line);
    }
}

/// Add a line that is not a template. Upstream uses it as one, and writes the
/// names of unknown keys.
fn add_text(w: &mut TemplateWriter, line: &str) {
    let mut rest = line;
    while let Some((_, after)) = rest.split_once("{{") {
        let Some((key, after)) = after.split_once("}}") else {
            break;
        };
        if w.get(key).is_empty() {
            w.set(key, key);
        }
        rest = after;
    }
    w.add(line);
}

pub(super) fn literal_suffix(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::UInt | BaseType::UChar | BaseType::UType | BaseType::UShort => "u",
        BaseType::ULong => "UL",
        BaseType::Long => "L",
        _ => "",
    }
}

pub(super) fn jvm_static(w: &mut TemplateWriter, wanted: bool) {
    if wanted {
        w.add("@JvmStatic");
    }
}

pub(super) fn companion_object(w: &mut TemplateWriter, body: Body<'_>) -> Result<(), CodeGenError> {
    w.add("companion object {");
    w.increment_indent();
    body(w)?;
    w.decrement_indent();
    w.add("}");
    Ok(())
}

/// `val name : type = body`
pub(super) fn property_one_line(w: &mut TemplateWriter, name: &str, ty: &str, value: &str) {
    w.set("_name", name);
    w.set("_type", ty);
    w.add("val {{_name}} : {{_type}} = \\");
    w.add(value);
}

/// `val name : type get() = body`
pub(super) fn getter_one_line(w: &mut TemplateWriter, name: &str, ty: &str, value: &str) {
    w.set("_name", name);
    w.set("_type", ty);
    w.add("val {{_name}} : {{_type}} get() = \\");
    w.add(value);
}

/// A function with a block body. `return_type` is empty for `Unit`.
pub(super) fn function(
    w: &mut TemplateWriter,
    name: &str,
    params: &str,
    return_type: &str,
    is_static: bool,
    body: Body<'_>,
) -> Result<(), CodeGenError> {
    w.set("name", name);
    w.set("params", params);
    let return_type = if return_type.is_empty() {
        String::new()
    } else {
        format!(": {return_type}")
    };
    w.set("return_type", return_type);
    jvm_static(w, is_static);
    w.add("fun {{name}}({{params}}) {{return_type}} {");
    w.increment_indent();
    body(w)?;
    w.decrement_indent();
    w.add("}");
    Ok(())
}

/// Narrow the binary search down, or `found` when the keys are equal.
pub(super) fn binary_search_step(w: &mut TemplateWriter, found: &str) {
    w.add("when {");
    w.increment_indent();
    w.add("comp > 0 -> span = middle");
    w.add("comp < 0 -> {");
    w.increment_indent();
    w.add("middle++");
    w.add("start += middle");
    w.add("span -= middle");
    w.decrement_indent();
    w.add("}");
    w.add("else -> {");
    w.increment_indent();
    w.add(found);
    w.decrement_indent();
    w.add("}");
    w.decrement_indent();
    w.add("}");
}

/// Whether a table can be created in one call: it has no inline struct, and
/// the JVM allows that many parameters.
pub(super) fn has_table_constructor(idl: &Idl<'_>, def: &StructDef) -> bool {
    let fields = || def.fields.iter().filter(|field| !field.deprecated);
    (1..127).contains(&fields().count()) && !fields().any(|field| idl.is_struct(&field.ty))
}

/// Start a table and add all fields, large ones first.
pub(super) fn table_constructor_body(w: &mut TemplateWriter, def: &StructDef, namer: &IdlNamer) {
    w.add(format!("builder.startTable({})", def.fields.len()));
    let sizes: &[usize] = if def.sortbysize { &[8, 4, 2, 1] } else { &[0] };
    for size in sizes {
        for field in def.fields.iter().rev() {
            let has_size = !def.sortbysize || *size == field.ty.base_type.size_of();
            if field.deprecated || !has_size {
                continue;
            }
            let argument = namer.field(field);
            let add = namer.legacy_kotlin_method("add", field, "");
            if field.is_scalar_optional() {
                w.add(format!("{argument}?.run {{ {add}(builder, {argument}) }}"));
            } else {
                let suffix = if field.is_scalar() { "" } else { "Offset" };
                w.add(format!("{add}(builder, {argument}{suffix})"));
            }
        }
    }
}
