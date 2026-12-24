//! Case conversions of upstream's `util.cpp`.

/// Upstream `Case`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Case {
    Keep,
    /// `TheQuickBrownFox`
    UpperCamel,
    /// `theQuickBrownFox`
    LowerCamel,
    /// `the_quick_brown_fox`
    Snake,
    /// `THE_QUICK_BROWN_FOX`
    ScreamingSnake,
    /// `the-quick-brown-fox`
    Dasher,
    /// Like `Snake`, with digits joined to the previous word: `foo_bar123_baz`
    Snake2,
}

/// Convert `input` from `input_case` to `output_case`.
pub(super) fn convert_case(input: &str, output_case: Case, input_case: Case) -> String {
    if output_case == Case::Keep {
        return input.to_string();
    }
    let snake = match input_case {
        Case::LowerCamel | Case::UpperCamel => to_snake_case(input, false),
        Case::Dasher => input.replace('-', "_"),
        _ => input.to_string(),
    };
    match output_case {
        Case::UpperCamel => to_camel_case(&snake, true),
        Case::LowerCamel => to_camel_case(&snake, false),
        Case::ScreamingSnake => to_snake_case(&snake, true),
        Case::Dasher => to_dasher(&snake),
        Case::Snake2 => snake_to_snake2(&snake),
        Case::Keep | Case::Snake => snake,
    }
}

/// `ConvertCase` with its default input case, `Snake`.
pub(super) fn convert_snake(input: &str, output_case: Case) -> String {
    convert_case(input, output_case, Case::Snake)
}

fn to_camel_case(input: &str, upper: bool) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match (i, c, next) {
            (0, '_', _) => {
                out.push(c);
                if let Some(next) = next.filter(char::is_ascii_alphabetic) {
                    out.push(next.to_ascii_uppercase());
                    i += 1;
                }
            }
            (0, ..) if upper => out.push(c.to_ascii_uppercase()),
            (0, ..) => out.push(c.to_ascii_lowercase()),
            (_, '_', Some(next)) => {
                out.push(next.to_ascii_uppercase());
                i += 1;
            }
            _ => out.push(c),
        }
        i += 1;
    }
    out
}

fn to_snake_case(input: &str, screaming: bool) -> String {
    let convert = |c: char| {
        if screaming {
            c.to_ascii_uppercase()
        } else {
            c.to_ascii_lowercase()
        }
    };
    let mut out = String::with_capacity(input.len() + 4);
    let mut previous: Option<char> = None;
    for c in input.chars() {
        if let Some(previous) = previous {
            let starts_word = c != '_'
                && !c.is_ascii_lowercase()
                && (previous.is_ascii_lowercase()
                    || (previous.is_ascii_digit() && !c.is_ascii_digit()));
            if starts_word {
                out.push('_');
            }
        }
        out.push(convert(c));
        previous = Some(c);
    }
    out
}

fn to_dasher(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    for (i, &c) in chars.iter().enumerate() {
        if c != '_' {
            out.push(c);
            continue;
        }
        let after_separator = i == 0 || chars[i - 1] == '/';
        let before_digit = chars.get(i + 1).is_some_and(char::is_ascii_digit);
        if !after_separator && !before_digit {
            out.push('-');
        }
    }
    out
}

fn snake_to_snake2(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len());
    for (i, &c) in chars.iter().enumerate() {
        let Some(&next) = chars.get(i + 1) else {
            out.push(c);
            break;
        };
        // Move the `_` until after the digits.
        if c == '_' && next.is_ascii_digit() {
            continue;
        }
        out.push(c);
        if c.is_ascii_digit() && next.is_ascii_lowercase() {
            out.push('_');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases of upstream's `util_test.cpp`.
    #[test]
    fn converts_like_upstream() {
        // Arrange
        let cases = [
            (
                "the_quick_brown_fox",
                Case::Snake,
                Case::UpperCamel,
                "TheQuickBrownFox",
            ),
            (
                "the_quick_brown_fox",
                Case::Snake,
                Case::LowerCamel,
                "theQuickBrownFox",
            ),
            (
                "the_quick_brown_fox",
                Case::Snake,
                Case::ScreamingSnake,
                "THE_QUICK_BROWN_FOX",
            ),
            (
                "the_quick_brown_fox",
                Case::Snake,
                Case::Dasher,
                "the-quick-brown-fox",
            ),
            (
                "the_quick_brown_fox",
                Case::Snake,
                Case::Keep,
                "the_quick_brown_fox",
            ),
            (
                "theQuickBrownFox",
                Case::LowerCamel,
                Case::Snake,
                "the_quick_brown_fox",
            ),
            (
                "TheQuickBrownFox",
                Case::UpperCamel,
                Case::Dasher,
                "the-quick-brown-fox",
            ),
            (
                "the-quick-brown-fox",
                Case::Dasher,
                Case::UpperCamel,
                "TheQuickBrownFox",
            ),
            ("single", Case::Snake, Case::Snake2, "single"),
            (
                "foo_bar_123baz_456",
                Case::Snake,
                Case::Snake2,
                "foo_bar123_baz456",
            ),
            ("foo_123_bar", Case::Snake, Case::Dasher, "foo123-bar"),
            ("__foo", Case::Snake, Case::UpperCamel, "_Foo"),
            ("foo_", Case::Snake, Case::UpperCamel, "Foo_"),
        ];

        for (input, from, to, expected) in cases {
            // Act
            let actual = convert_case(input, to, from);

            // Assert
            assert_eq!(actual, expected, "{input} to {to:?}");
        }
    }
}
