//! Compares Java and Kotlin code with that of the official `flatc`, except for
//! what is different on purpose so that no data is lost or misread; see the
//! table in `docs/swift-java-kotlin.md`.

/// The functions that sort and search by key, and the one of ours that they
/// call.
const KEY_FUNCTIONS: &[&str] = &[
    "protected int keysCompare(",
    "public static ",
    "private static int __compare_keys(",
    "override fun keysCompare(",
    "fun __lookup_by_key(",
    "private fun __compare_keys(",
];

fn is_key_function(line: &str) -> bool {
    let line = line.trim_start();
    KEY_FUNCTIONS.iter().any(|start| line.starts_with(start))
        && (line.contains(" keysCompare(")
            || line.contains(" __lookup_by_key(")
            || line.contains(" __compare_keys("))
        && line.contains('{')
}

fn is_helper(line: &str) -> bool {
    line.contains(" __compare_keys(") && line.trim_start().starts_with("private ")
}

/// The lines without the bodies of the key functions. Only the header of the
/// helper is dropped as well, since upstream has none.
fn comparable_lines(code: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    let mut code_lines = code.split('\n');
    while let Some(line) = code_lines.next() {
        if !is_key_function(line) {
            lines.push(line);
            continue;
        }
        if is_helper(line) {
            // Java has an empty line before it.
            if lines.last() == Some(&"") {
                lines.pop();
            }
        } else {
            lines.push(line.split_once('{').map_or(line, |(header, _)| header));
        }
        if !line.ends_with('}') {
            let indent = line.len() - line.trim_start().len();
            let end = format!("{}}}", &line[..indent]);
            while code_lines.next().is_some_and(|line| line != end) {}
        }
    }
    lines
}

/// Whether the table has an optional scalar with this name in `add…`.
fn has_optional(official: &[&str], added: &str) -> bool {
    let java = format!("  public boolean has{added}() {{ return 0 != __offset(");
    official.iter().any(|line| {
        let kotlin = line
            .strip_prefix("    val ")
            .and_then(|line| line.split_once(" : "))
            .is_some_and(|(name, ty)| ty.ends_with('?') && name.eq_ignore_ascii_case(added));
        kotlin || line.starts_with(&java)
    })
}

/// `add…(slot, value, default)` in parts: what precedes `(`, and the arguments.
fn add_call(line: &str) -> Option<(&str, [&str; 3])> {
    let (start, call) = line.split_once("builder.add")?;
    let (method, arguments) = call.split_once('(')?;
    let arguments = arguments.strip_suffix("; }").unwrap_or(arguments);
    let (slot, rest) = arguments.strip_suffix(')')?.split_once(", ")?;
    let (value, default) = rest.rsplit_once(", ")?;
    let start = &line[..start.len() + "builder.add".len() + method.len()];
    Some((start, [slot, value, default]))
}

fn added_name(line: &str) -> Option<&str> {
    let (_, rest) = line.split_once(" add")?;
    Some(rest.split_once('(')?.0)
}

/// How ours writes an optional scalar, for which upstream has `line`.
fn unconditional_add(line: &str) -> Option<Vec<String>> {
    let (start, [slot, value, _]) = add_call(line)?;
    if line.ends_with("; }") {
        return Some(vec![format!("{start}({value}); builder.slot({slot}); }}")]);
    }
    let (signature, call) = start.split_once("= ")?;
    Some(vec![
        format!("{signature} {{"),
        format!("            {call}({value})"),
        format!("            builder.slot({slot})"),
        "        }".to_string(),
    ])
}

/// Whether the lines only differ in an unsigned default that ours writes as the
/// signed number with the same bits.
fn is_signed_default(official: &str, ours: &str) -> bool {
    let (Some((start, [slot, value, official])), Some((our_start, [our_slot, our_value, ours]))) =
        (add_call(official), add_call(ours))
    else {
        return false;
    };
    let Ok(bits) = official.parse::<u64>() else {
        return false;
    };
    let signed = match value.rsplit_once(".to") {
        Some((_, "Byte()")) => i64::from(bits as u8 as i8),
        Some((_, "Short()")) => i64::from(bits as u16 as i16),
        Some((_, "Int()")) => i64::from(bits as u32 as i32),
        Some((_, "Long()")) => bits as i64,
        _ => return false,
    };
    let is_same = match ours {
        "Long.MIN_VALUE" => signed == i64::MIN,
        _ => ours == signed.to_string(),
    };
    is_same && (start, slot, value) == (our_start, our_slot, our_value)
}

/// Whether ours only adds the mask for an unsigned array element.
fn is_masked_element(official: &str, ours: &str) -> bool {
    ours.contains("(int j) { return bb.get")
        && [" & 0xFF; }", " & 0xFFFF; }", " & 0xFFFFFFFFL; }"]
            .iter()
            .filter_map(|mask| ours.strip_suffix(mask))
            .any(|ours| official.strip_suffix("; }") == Some(ours))
}

/// Number of lines about the member `NONE`, which upstream gives an enum
/// without members.
fn added_member(official: &[&str]) -> usize {
    let is_constant = official.first().is_some_and(|line| {
        let line = line.trim_start();
        (line.starts_with("public static final ") && line.contains(" NONE = "))
            || line.starts_with("const val NONE: ")
    });
    if !is_constant {
        return 0;
    }
    let names = official[1..].iter().take_while(|line| {
        line.is_empty()
            || line.ends_with("names = { \"NONE\", };")
            || line.contains(" String name(int e) ")
            || line.contains("val names : Array<String> = arrayOf(\"NONE\")")
            || line.contains("fun name(e: Int) : String = ")
    });
    1 + names.count()
}

/// The first difference that is not deliberate.
pub fn difference(official: &str, ours: &str) -> Option<String> {
    let official = comparable_lines(official);
    let ours = comparable_lines(ours);
    let (mut i, mut j) = (0, 0);
    while i < official.len() && j < ours.len() {
        let (expected, actual) = (official[i], ours[j]);
        if expected == actual
            || is_signed_default(expected, actual)
            || is_masked_element(expected, actual)
        {
            i += 1;
            j += 1;
            continue;
        }
        let optional = added_name(expected)
            .filter(|name| has_optional(&official, name))
            .and_then(|_| unconditional_add(expected))
            .filter(|lines| {
                ours[j..].starts_with(&lines.iter().map(String::as_str).collect::<Vec<_>>())
            });
        if let Some(lines) = optional {
            i += 1;
            j += lines.len();
            continue;
        }
        match added_member(&official[i..]) {
            0 => return Some(format!("expected: {expected:?}\n  actual:   {actual:?}")),
            count => i += count,
        }
    }
    (official.len() - i != ours.len() - j)
        .then(|| format!("{} comparable lines, not {}", official.len(), ours.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_optional_scalars_may_be_written_unconditionally() {
        // Arrange
        let add = "  public static void addA(FlatBufferBuilder builder, int a) \
                   { builder.addInt(0, a, 0); }";
        let ours = "  public static void addA(FlatBufferBuilder builder, int a) \
                    { builder.addInt(a); builder.slot(0); }";
        let has = "  public boolean hasA() { return 0 != __offset(4); }";

        // Act
        let optional = difference(&format!("{has}\n{add}"), &format!("{has}\n{ours}"));
        let not_optional = difference(add, ours);

        // Assert
        assert_eq!(optional, None);
        assert!(not_optional.is_some());
    }

    #[test]
    fn a_signed_default_must_have_the_same_bits() {
        // Arrange
        let add = |default: &str| format!("= builder.addByte(1, a.toByte(), {default})");

        // Act
        let results = ["-56", "-55"].map(|ours| difference(&add("200"), &add(ours)));

        // Assert
        assert_eq!(results[0], None);
        assert!(results[1].is_some());
    }

    #[test]
    fn other_changes_and_missing_lines_are_differences() {
        // Arrange
        let official = "a\nb\nc";

        // Act
        let results = ["a\nx\nc", "a\nb", "a\nb\nc\nd"].map(|ours| difference(official, ours));

        // Assert
        assert!(results.iter().all(Option::is_some), "{results:?}");
    }
}

/// Whether `message` is one of our errors for schemas whose official code does
/// not compile.
pub fn is_deliberate_error(message: &str) -> bool {
    [
        "from inside a namespace, because it has no namespace itself",
        "only numeric, enum and string keys are supported",
        "have the same Java name",
        "have the same Kotlin name",
    ]
    .iter()
    .any(|reason| message.contains(reason))
}
