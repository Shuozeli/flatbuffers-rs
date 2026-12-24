//! Compares Swift code with that of the official `flatc`, except for what is
//! different on purpose; see the table in `docs/swift-java-kotlin.md`.

/// Whether a line is one of the checks for `InlineArray`. Upstream leaves them
/// out if the file also has unions or optional scalars.
fn is_availability_check(line: &str) -> bool {
    matches!(line, "#if compiler(>=6.2)" | "#endif") || line.starts_with("@available(")
}

fn is_sort_function(line: &str) -> bool {
    line.contains(" static func sortVectorOf") && line.contains("(offsets:[Offset]")
}

/// The lines without availability checks and without the functions that sort
/// and search by a string or enum key, and the number of tables with a key.
fn comparable_lines(code: &str) -> (Vec<String>, usize) {
    let mut lines = Vec::new();
    let mut keys = 0;
    let mut code_lines = code.split('\n');
    while let Some(line) = code_lines.next() {
        if is_sort_function(line) {
            keys += 1;
            // The search function follows; it ends with `return nil }`.
            let mut functions = vec![line];
            for line in code_lines.by_ref() {
                functions.push(line);
                if line == "    return nil" {
                    break;
                }
            }
            functions.extend(code_lines.next());
            lines.extend(scalar_key_functions(&functions));
        } else if !is_availability_check(line) {
            lines.push(line.to_string());
        }
    }
    (lines, keys)
}

/// The functions for a scalar key, without the expression that reads the key of
/// a table: upstream reads one that was left out from the wrong place. Empty
/// for strings, which upstream compares as signed bytes, and for enums, for
/// which its code does not compile.
fn scalar_key_functions(functions: &[&str]) -> Vec<String> {
    let is_scalar = functions.iter().any(|line| {
        BASIC_TYPES
            .iter()
            .any(|ty| line.contains(&format!("lookupByKey(vector: Int32, key: {ty}, ")))
    });
    if !is_scalar {
        return Vec::new();
    }
    let without_value = |line: &&str| match line.split_once("let value = ") {
        Some((indentation, _)) => format!("{indentation}let value"),
        None => line.to_string(),
    };
    functions.iter().map(without_value).collect()
}

const BASIC_TYPES: &[&str] = &[
    "Int8", "UInt8", "Int16", "UInt16", "Int32", "UInt32", "Int64", "UInt64", "Float32", "Double",
];

/// `line` without the default in a call of `fbb.add`.
fn without_default(line: &str) -> Option<String> {
    let (start, rest) = line.split_once(", def: ")?;
    let (_, end) = rest.split_once(", at: ")?;
    start
        .contains("fbb.add(element: ")
        .then(|| format!("{start}, at: {end}"))
}

/// The first difference that is not deliberate.
pub fn difference(official: &str, ours: &str) -> Option<String> {
    let (official, official_keys) = comparable_lines(official);
    let (ours, our_keys) = comparable_lines(ours);
    if official_keys != our_keys {
        return Some(format!("{official_keys} tables with a key, not {our_keys}"));
    }
    // A key is written even if it has its default.
    let mut keys_seen = 0;
    for (expected, actual) in official.iter().zip(&ours) {
        // Upstream packs vectors of structs in the reverse order.
        let in_order = actual.replace(".reversed() {", " {");
        if *expected == in_order {
            continue;
        }
        if without_default(expected).as_ref() != Some(actual) || keys_seen == official_keys {
            return Some(format!("expected: {expected:?}\n  actual:   {actual:?}"));
        }
        keys_seen += 1;
    }
    (official.len() != ours.len())
        .then(|| format!("{} comparable lines, not {}", official.len(), ours.len()))
}

/// Whether `message` is about a key for which upstream's code does not compile,
/// or about two names that become the same one.
pub fn is_deliberate_error(message: &str) -> bool {
    message.contains("keys are supported for Swift")
        || message.contains("have the same Swift name")
        || (message.contains("key field") && message.contains("must be a scalar or string type"))
}
