//! Upstream's template-based `CodeWriter`.

use std::collections::HashMap;

use crate::codegen::CodeGenError;

/// Collects lines in which `{{KEY}}` is replaced by the value last set for
/// `KEY`. A line that ends with `\` is not followed by a line break.
#[derive(Debug, Default)]
pub(super) struct TemplateWriter {
    values: HashMap<String, String>,
    out: String,
    pad: String,
    level: usize,
    /// The previous text ended with `\`.
    continues: bool,
    missing: Option<String>,
    keeps_unknown_keys: bool,
}

impl TemplateWriter {
    /// A writer that indents each level by `pad`.
    pub fn new(pad: &str) -> Self {
        Self {
            pad: pad.to_string(),
            ..Self::default()
        }
    }

    /// Write an unknown key as it is instead of failing, as upstream does, for
    /// templates that contain text of the user.
    pub fn keep_unknown_keys(&mut self) {
        self.keeps_unknown_keys = true;
    }

    pub fn set(&mut self, key: &str, value: impl Into<String>) {
        self.values.insert(key.to_string(), value.into());
    }

    /// The value of `key`, empty if it was never set.
    pub fn get(&self, key: &str) -> &str {
        self.values.get(key).map_or("", String::as_str)
    }

    /// Upstream `operator+=`.
    pub fn add(&mut self, text: impl AsRef<str>) {
        let text = text.as_ref();
        if !self.continues && !text.is_empty() {
            for _ in 0..self.level {
                self.out.push_str(&self.pad);
            }
        }
        let mut rest = text;
        while let Some(begin) = rest.find("{{") {
            let Some(end) = rest.find("}}").filter(|end| *end >= begin) else {
                break;
            };
            self.out.push_str(&rest[..begin]);
            let key = &rest[begin + 2..end];
            match self.values.get(key) {
                Some(value) => self.out.push_str(value),
                None if self.keeps_unknown_keys => self.out.push_str(key),
                None => {
                    self.missing.get_or_insert_with(|| key.to_string());
                }
            }
            rest = &rest[end + 2..];
        }
        match rest.strip_suffix('\\') {
            Some(rest) => {
                self.out.push_str(rest);
                self.continues = true;
            }
            None => {
                self.out.push_str(rest);
                self.out.push('\n');
                self.continues = false;
            }
        }
    }

    /// Add several lines. The first line break of `text` is left out, for text
    /// that starts below its quote.
    pub fn add_lines(&mut self, text: &str) {
        for line in text.strip_prefix('\n').unwrap_or(text).lines() {
            self.add(line);
        }
    }

    /// Add a line that may end with `\`.
    pub fn add_comment(&mut self, text: &str) {
        self.add(text);
        if self.continues {
            self.out.push_str("\\\n");
            self.continues = false;
        }
    }

    pub fn increment_indent(&mut self) {
        self.level += 1;
    }

    pub fn decrement_indent(&mut self) {
        self.level = self.level.saturating_sub(1);
    }

    /// The finished text, or an error if a template used an unknown key.
    pub fn finish(self) -> Result<String, CodeGenError> {
        match self.missing {
            Some(key) => Err(CodeGenError::Internal(format!(
                "no value for template key '{key}'"
            ))),
            None => Ok(self.out),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_keys_and_joins_continued_lines() {
        // Arrange
        let mut writer = TemplateWriter::new("  ");
        writer.set("NAME", "Foo");
        writer.increment_indent();

        // Act
        writer.add("void {{NAME}}(\\");
        writer.add("int x);");
        writer.add("");
        let text = writer.finish().unwrap();

        // Assert
        assert_eq!(text, "  void Foo(int x);\n\n");
    }

    #[test]
    fn keeps_a_backslash_at_the_end_of_a_comment() {
        // Arrange
        let mut writer = TemplateWriter::new("  ");

        // Act
        writer.add_comment("/// C:\\");
        writer.add("int x;");
        let text = writer.finish().unwrap();

        // Assert
        assert_eq!(text, "/// C:\\\nint x;\n");
    }

    #[test]
    fn reports_an_unknown_key() {
        // Arrange
        let mut writer = TemplateWriter::new("");

        // Act
        writer.add("{{NOPE}}");
        let result = writer.finish();

        // Assert
        assert!(matches!(result, Err(CodeGenError::Internal(message)) if message.contains("NOPE")));
    }
}
