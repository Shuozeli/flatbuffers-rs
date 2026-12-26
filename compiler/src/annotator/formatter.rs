//! Writes annotated sections in the `.afb` text format of `flatc`.

use crate::annotator::sections::{is_printable, Region, Section, SectionType, Status, ValueType};

const BYTES_PER_LINE: usize = 8;
const MIN_VALUE_WIDTH: usize = 20;

pub(crate) fn format_afb(
    binary: &[u8],
    sections: &[Section],
    schema_file: &str,
    binary_file: &str,
    sparse_vectors: bool,
) -> String {
    let offset_width = match binary.len() {
        0..=0xFF => 2,
        0x100..=0xFFFF => 4,
        0x1_0000..=0xFF_FFFF => 6,
        _ => 8,
    };
    let regions = || sections.iter().flat_map(|section| &section.regions);
    let mut writer = Writer {
        binary,
        offset_width,
        type_width: regions()
            .map(|region| type_text(region).len())
            .max()
            .unwrap_or(0),
        // The value of an array is split in lines.
        value_width: regions()
            .filter(|region| region.array_length == 0)
            .map(|region| value_text(binary, region, offset_width).len())
            .fold(MIN_VALUE_WIDTH, usize::max),
        out: Vec::new(),
    };

    writer.text("// Annotated Flatbuffer Binary\n//\n");
    if !schema_file.is_empty() {
        writer.text(&format!("// Schema file: {schema_file}\n"));
    }
    writer.text(&format!("// Binary file: {binary_file}\n"));
    for section in sections {
        writer.section(section, sparse_vectors);
    }
    // A string may be invalid UTF-8, or be split inside of a character.
    String::from_utf8_lossy(&writer.out).into_owned()
}

struct Writer<'a> {
    binary: &'a [u8],
    offset_width: usize,
    type_width: usize,
    value_width: usize,
    out: Vec<u8>,
}

impl Writer<'_> {
    fn text(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
    }

    fn padded(&mut self, text: &[u8], width: usize) {
        self.out.extend_from_slice(text);
        self.spaces(width.saturating_sub(text.len()));
    }

    fn spaces(&mut self, count: usize) {
        self.out.resize(self.out.len() + count, b' ');
    }

    fn section(&mut self, section: &Section, sparse_vectors: bool) {
        self.text(&format!("\n{}", section_text(section.section_type)));
        if !section.name.is_empty() {
            self.text(&format!(" ({})", section.name));
        }
        self.text(":");
        let is_vector = matches!(
            section.section_type,
            SectionType::Vector | SectionType::Vector64
        );
        match section.regions.as_slice() {
            // Only the length, and the first and the last element.
            [length, first, omitted @ .., last]
                if sparse_vectors && is_vector && omitted.len() > 1 =>
            {
                self.region(length);
                self.region(first);
                self.text(&format!("\n  <{} regions omitted>", omitted.len()));
                self.region(last);
            }
            regions => {
                for region in regions {
                    self.region(region);
                }
            }
        }
        self.text("\n");
    }

    fn region(&mut self, region: &Region) {
        let start = region.offset as usize;
        let bytes = &self.binary[start..start + region.length as usize];
        let value = value_text(self.binary, region, self.offset_width);
        for (line, chunk) in bytes.chunks(BYTES_PER_LINE).enumerate() {
            let position = line * BYTES_PER_LINE;
            let offset = start + position;
            let width = self.offset_width;
            self.text(&format!("\n  +0x{offset:0width$X} |"));
            for byte in chunk {
                self.text(&format!(" {byte:02X}"));
            }
            self.spaces((BYTES_PER_LINE - chunk.len()) * 3);
            self.text(" |");
            if line == 0 {
                let type_width = self.type_width;
                self.text(" ");
                self.padded(type_text(region).as_bytes(), type_width);
                self.text(" | ");
                let is_array = region.array_length > 0;
                let first = if is_array {
                    &value[..value.len().min(BYTES_PER_LINE)]
                } else {
                    &value[..]
                };
                self.padded(first, self.value_width);
                self.text(&format!(" | {}", comment_text(region)));
            } else {
                let rest = value.get(position..).unwrap_or_default();
                self.text(" ");
                self.spaces(self.type_width + 1);
                self.text("| ");
                self.out
                    .extend_from_slice(&rest[..rest.len().min(BYTES_PER_LINE)]);
            }
        }
    }
}

fn section_text(section_type: SectionType) -> &'static str {
    match section_type {
        SectionType::Unknown => "unknown",
        SectionType::Header => "header",
        SectionType::Table => "table",
        SectionType::RootTable => "root_table",
        SectionType::VTable => "vtable",
        SectionType::String => "string",
        SectionType::Vector => "vector",
        SectionType::Vector64 => "vector64",
        SectionType::Union => "union",
        SectionType::Padding => "padding",
    }
}

fn type_text(region: &Region) -> String {
    let name = match region.value_type {
        ValueType::Unknown => "?uint8_t",
        ValueType::UOffset => "UOffset32",
        ValueType::UOffset64 => "UOffset64",
        ValueType::SOffset => "SOffset32",
        ValueType::VOffset => "VOffset16",
        ValueType::Char => "char",
        ValueType::U8 => "uint8_t",
        ValueType::U16 => "uint16_t",
        ValueType::I16 => "int16_t",
        ValueType::U32 => "uint32_t",
        ValueType::I64 => "int64_t",
        ValueType::U64 => "uint64_t",
        ValueType::F32 => "float",
        ValueType::F64 => "double",
        ValueType::UType => "UType8",
    };
    match region.array_length {
        0 => name.to_string(),
        length => format!("{name}[{length}]"),
    }
}

fn value_text(binary: &[u8], region: &Region, offset_width: usize) -> Vec<u8> {
    let start = region.offset as usize;
    let bytes = &binary[start..start + region.length as usize];
    if region.array_length > 0 {
        return match region.value_type {
            ValueType::Char => bytes.to_vec(),
            _ => bytes
                .iter()
                .map(|byte| if is_printable(*byte) { *byte } else { b'.' })
                .collect(),
        };
    }

    // Regions with a single value have the size of their type.
    let mut raw = [0; 8];
    raw[..bytes.len()].copy_from_slice(bytes);
    let unsigned = u64::from_le_bytes(raw);
    let value = match region.value_type {
        ValueType::Unknown => return Vec::new(),
        ValueType::Char => (unsigned as i8).to_string(),
        ValueType::I16 => (unsigned as i16).to_string(),
        ValueType::SOffset => (unsigned as i32).to_string(),
        ValueType::I64 => (unsigned as i64).to_string(),
        ValueType::F32 => float_text(f32::from_bits(unsigned as u32).into()),
        ValueType::F64 => float_text(f64::from_bits(unsigned)),
        _ => unsigned.to_string(),
    };
    let hex_width = bytes.len() * 2;
    let mut text = format!("0x{unsigned:0hex_width$X} ({value})");
    if matches!(
        region.value_type,
        ValueType::UOffset | ValueType::UOffset64 | ValueType::SOffset
    ) {
        text.push_str(&format!(" Loc: 0x{:0offset_width$X}", region.points_to));
    }
    text.into_bytes()
}

/// Writes a number with six significant digits, like `%g` of C.
fn float_text(value: f64) -> String {
    const DIGITS: i32 = 6;
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() || value == 0.0 {
        return value.to_string();
    }
    let scientific = format!("{value:.*e}", DIGITS as usize - 1);
    let (mantissa, exponent) = scientific
        .split_once('e')
        .expect("`e` format has an exponent");
    let exponent: i32 = exponent.parse().expect("an exponent is an integer");
    let trim = |text: &str| match text.contains('.') {
        true => text.trim_end_matches('0').trim_end_matches('.').to_string(),
        false => text.to_string(),
    };
    if (-4..DIGITS).contains(&exponent) {
        let decimals = (DIGITS - 1 - exponent) as usize;
        trim(&format!("{value:.decimals$}"))
    } else {
        let sign = if exponent < 0 { '-' } else { '+' };
        format!("{}e{sign}{:02}", trim(mantissa), exponent.abs())
    }
}

fn comment_text(region: &Region) -> String {
    let comment = &region.comment;
    match &region.status {
        Status::Ok => comment.clone(),
        Status::NoReferences => "WARN: nothing refers to this section.".to_string(),
        Status::CorruptedPadding => "WARN: could be corrupted padding region.".to_string(),
        Status::PaddingLength => "WARN: padding is longer than expected.".to_string(),
        Status::OffsetOutOfBinary => {
            format!("ERROR: {comment}. Invalid offset, points outside the binary.")
        }
        Status::Incomplete(expected) => {
            format!("ERROR: {comment}. Incomplete binary, expected to read {expected} bytes.")
        }
        Status::TooLong => format!("ERROR: {comment}. Longer than the binary."),
        Status::TooShort => format!("ERROR: {comment}. Shorter than the minimum length: "),
        Status::RequiredFieldNotPresent => {
            format!("ERROR: {comment}. Required field is not present.")
        }
        Status::InvalidUnionType => format!("ERROR: {comment}. Invalid union type value."),
        Status::Cycle => format!("ERROR: {comment}. Invalid offset, cycle detected."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_is_written_with_six_significant_digits() {
        // Arrange
        let values = [
            1.0,
            0.0,
            -2.5,
            3.14159265,
            98.6,
            1234567.0,
            100000.0,
            0.0001,
            0.00001234,
            1e300,
            f64::INFINITY,
            f64::NAN,
        ];

        // Act
        let text = values.map(float_text);

        // Assert
        assert_eq!(
            text,
            [
                "1",
                "0",
                "-2.5",
                "3.14159",
                "98.6",
                "1.23457e+06",
                "100000",
                "0.0001",
                "1.234e-05",
                "1e+300",
                "inf",
                "nan",
            ]
        );
    }
}
