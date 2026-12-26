//! Splits a FlatBuffers binary into annotated sections, like the
//! `BinaryAnnotator` of `flatc`.
//!
//! A corrupt binary is not an error here: the part that cannot be read is
//! annotated with what is wrong with it, and the rest is still annotated.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt::Write;

use crate::schema::resolved::{
    ResolvedEnum, ResolvedField, ResolvedObject, ResolvedSchema, ResolvedType,
};
use crate::schema::BaseType;

use crate::annotator::region::WalkError;

/// The smallest buffer: root offset, vtable offset, vtable size, table size.
const MIN_BUFFER_SIZE: usize = 12;
const FILE_IDENTIFIER_LENGTH: u64 = 4;
/// Tables nested deeper than a verifier accepts are not annotated.
const MAX_DEPTH: usize = 64;

/// How the bytes of a region are to be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ValueType {
    Unknown,
    UOffset,
    UOffset64,
    SOffset,
    VOffset,
    Char,
    U8,
    U16,
    I16,
    U32,
    I64,
    U64,
    F32,
    F64,
    UType,
}

impl ValueType {
    /// `flatc` shows `byte` and `int` as unsigned.
    fn of(base_type: BaseType) -> Self {
        match base_type {
            BaseType::BASE_TYPE_U_TYPE => Self::UType,
            BaseType::BASE_TYPE_BOOL | BaseType::BASE_TYPE_BYTE | BaseType::BASE_TYPE_U_BYTE => {
                Self::U8
            }
            BaseType::BASE_TYPE_SHORT => Self::I16,
            BaseType::BASE_TYPE_U_SHORT => Self::U16,
            BaseType::BASE_TYPE_INT | BaseType::BASE_TYPE_U_INT => Self::U32,
            BaseType::BASE_TYPE_LONG => Self::I64,
            BaseType::BASE_TYPE_U_LONG => Self::U64,
            BaseType::BASE_TYPE_FLOAT => Self::F32,
            BaseType::BASE_TYPE_DOUBLE => Self::F64,
            _ => Self::Unknown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    NoReferences,
    CorruptedPadding,
    PaddingLength,
    OffsetOutOfBinary,
    /// Not enough bytes are left for a value of this size.
    Incomplete(u64),
    TooLong,
    TooShort,
    RequiredFieldNotPresent,
    InvalidUnionType,
    Cycle,
}

#[derive(Debug, Clone)]
pub(crate) struct Region {
    pub offset: u64,
    pub length: u64,
    pub value_type: ValueType,
    /// The number of values, or 0 when the region is a single one.
    pub array_length: u64,
    /// For an offset: the absolute position it points to.
    pub points_to: u64,
    pub status: Status,
    pub comment: String,
}

impl Region {
    fn value(offset: u64, length: u64, value_type: ValueType, comment: impl Into<String>) -> Self {
        Self {
            offset,
            length,
            value_type,
            array_length: 0,
            points_to: 0,
            status: Status::Ok,
            comment: comment.into(),
        }
    }

    fn bytes(offset: u64, length: u64, value_type: ValueType, comment: impl Into<String>) -> Self {
        Self {
            array_length: length,
            ..Self::value(offset, length, value_type, comment)
        }
    }

    fn pointing_to(mut self, target: u64) -> Self {
        self.points_to = target;
        self
    }

    fn status(mut self, status: Status) -> Self {
        self.status = status;
        self
    }

    pub(crate) fn end(&self) -> u64 {
        self.offset + self.length
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SectionType {
    Unknown,
    Header,
    Table,
    RootTable,
    VTable,
    String,
    Vector,
    Vector64,
    Union,
    Padding,
}

#[derive(Debug, Clone)]
pub(crate) struct Section {
    pub name: String,
    pub section_type: SectionType,
    /// In order of their offsets, and never empty.
    pub regions: Vec<Region>,
}

impl Section {
    fn end(&self) -> u64 {
        self.regions.last().map_or(0, Region::end)
    }
}

#[derive(Clone, Copy)]
struct Entry<'a> {
    /// `None` for a field that the schema does not know.
    field: Option<&'a ResolvedField>,
    offset_from_table: u16,
}

#[derive(Clone)]
struct VTable<'a> {
    fields: BTreeMap<u32, Entry<'a>>,
    table_size: u16,
}

/// The regions of `binary`, grouped in sections and ordered by offset.
pub(crate) fn annotate(
    binary: &[u8],
    schema: &ResolvedSchema,
    root: usize,
    size_prefixed: bool,
) -> Result<Vec<Section>, WalkError> {
    if binary.len() < MIN_BUFFER_SIZE {
        return Err(WalkError::OutOfBounds {
            offset: 0,
            size: MIN_BUFFER_SIZE,
            buf_len: binary.len(),
        });
    }
    let mut annotator = Annotator {
        binary,
        schema,
        vtables: HashMap::new(),
        open_tables: HashSet::new(),
        sections: BTreeMap::new(),
    };
    let root_table = annotator.object(root)?;
    let root_offset = annotator.build_header(root_table, size_prefixed);
    if let Some(root_offset) = root_offset.filter(|offset| annotator.contains(*offset)) {
        annotator.build_table(root_offset, SectionType::RootTable, root, 0)?;
    }
    annotator.add_missing_regions();
    annotator.add_missing_sections();
    Ok(annotator.sections.into_values().collect())
}

struct Annotator<'a> {
    binary: &'a [u8],
    schema: &'a ResolvedSchema,
    /// By offset, then by the table type, since tables of different types may
    /// share one.
    vtables: HashMap<u64, Vec<(usize, VTable<'a>)>>,
    /// Tables whose section is not complete yet. Reaching one again is a cycle.
    open_tables: HashSet<u64>,
    sections: BTreeMap<u64, Section>,
}

impl<'a> Annotator<'a> {
    fn object(&self, index: usize) -> Result<&'a ResolvedObject, WalkError> {
        self.schema
            .objects
            .get(index)
            .ok_or(WalkError::ObjectIndexOutOfRange {
                index,
                count: self.schema.objects.len(),
            })
    }

    fn enum_of(&self, ty: &ResolvedType, context: &str) -> Result<&'a ResolvedEnum, WalkError> {
        let index = type_index(ty, context)?;
        self.schema
            .enums
            .get(index)
            .ok_or(WalkError::EnumIndexOutOfRange {
                index,
                count: self.schema.enums.len(),
            })
    }

    /// The union whose type field has values of `base_type`, which is `UType`
    /// or the underlying type of the union.
    fn union_of_type_field(
        &self,
        base_type: BaseType,
        ty: &ResolvedType,
    ) -> Option<&'a ResolvedEnum> {
        let index = ty.index.and_then(|index| usize::try_from(index).ok())?;
        let enum_def = self.schema.enums.get(index)?;
        (base_type.is_scalar() && enum_def.is_union).then_some(enum_def)
    }

    fn len(&self) -> u64 {
        self.binary.len() as u64
    }

    fn contains(&self, offset: u64) -> bool {
        offset < self.len()
    }

    /// Whether `length` bytes from `start` end inside the binary.
    fn fits(&self, start: u64, length: u64) -> bool {
        start
            .checked_add(length)
            .is_some_and(|end| end <= self.len())
    }

    fn remaining(&self, offset: u64) -> u64 {
        self.len().saturating_sub(offset)
    }

    fn read<const N: usize>(&self, offset: u64) -> Option<[u8; N]> {
        let start = usize::try_from(offset).ok()?;
        self.binary
            .get(start..start.checked_add(N)?)?
            .try_into()
            .ok()
    }

    fn read_u8(&self, offset: u64) -> Option<u8> {
        self.read(offset).map(u8::from_le_bytes)
    }

    fn read_u16(&self, offset: u64) -> Option<u16> {
        self.read(offset).map(u16::from_le_bytes)
    }

    fn read_u32(&self, offset: u64) -> Option<u64> {
        self.read(offset)
            .map(|bytes| u32::from_le_bytes(bytes).into())
    }

    fn read_u64(&self, offset: u64) -> Option<u64> {
        self.read(offset).map(u64::from_le_bytes)
    }

    /// An integer of any type, with the bits of a `ulong`.
    fn read_integer(&self, offset: u64, base_type: BaseType) -> Option<i64> {
        match base_type {
            BaseType::BASE_TYPE_BYTE => self.read(offset).map(|b| i8::from_le_bytes(b).into()),
            BaseType::BASE_TYPE_SHORT => self.read(offset).map(|b| i16::from_le_bytes(b).into()),
            BaseType::BASE_TYPE_U_SHORT => self.read_u16(offset).map(i64::from),
            BaseType::BASE_TYPE_INT => self.read(offset).map(|b| i32::from_le_bytes(b).into()),
            BaseType::BASE_TYPE_U_INT => self.read(offset).map(|b| u32::from_le_bytes(b).into()),
            BaseType::BASE_TYPE_LONG | BaseType::BASE_TYPE_U_LONG => {
                self.read(offset).map(i64::from_le_bytes)
            }
            _ => self.read_u8(offset).map(i64::from),
        }
    }

    fn bytes(&self, offset: u64, length: u64) -> &'a [u8] {
        &self.binary[offset as usize..(offset + length) as usize]
    }

    /// The rest of the binary, which is too short for a value of `expected`
    /// bytes.
    fn incomplete(&self, offset: u64, expected: u64, comment: impl Into<String>) -> Region {
        let remaining = self.remaining(offset);
        Region::bytes(offset, remaining, ValueType::Unknown, comment)
            .status(Status::Incomplete(expected))
    }

    fn add_section(
        &mut self,
        offset: u64,
        name: impl Into<String>,
        section_type: SectionType,
        regions: Vec<Region>,
    ) {
        if regions.is_empty() {
            return;
        }
        self.sections.entry(offset).or_insert_with(|| Section {
            name: name.into(),
            section_type,
            regions,
        });
    }

    fn is_in_section(&self, offset: u64) -> bool {
        self.sections
            .range(..=offset)
            .next_back()
            .is_some_and(|(start, section)| *start == offset || offset < section.end())
    }

    /// Returns the position of the root table.
    fn build_header(&mut self, root: &ResolvedObject, size_prefixed: bool) -> Option<u64> {
        let mut regions = Vec::new();
        let mut offset = 0;
        if size_prefixed {
            let fits = |size: &u64| *size <= self.len();
            if self.read_u64(0).filter(fits).is_some() {
                regions.push(Region::value(0, 8, ValueType::U64, "size prefix"));
                offset = 8;
            } else if self.read_u32(0).filter(fits).is_some() {
                regions.push(Region::value(0, 4, ValueType::U32, "size prefix"));
                offset = 4;
            }
        }

        let root_offset = offset + self.read_u32(offset)?;
        let comment = format!("offset to root table `{}`", root.fully_qualified_name());
        let region = Region::value(offset, 4, ValueType::UOffset, comment).pointing_to(root_offset);
        regions.push(region.status(self.offset_status(root_offset)));
        offset += 4;

        if self.fits(offset, FILE_IDENTIFIER_LENGTH)
            && self
                .bytes(offset, FILE_IDENTIFIER_LENGTH)
                .iter()
                .all(|byte| is_printable(*byte))
        {
            regions.push(Region::bytes(
                offset,
                FILE_IDENTIFIER_LENGTH,
                ValueType::Char,
                "File Identifier",
            ));
        }
        self.add_section(0, "", SectionType::Header, regions);
        Some(root_offset)
    }

    fn offset_status(&self, target: u64) -> Status {
        if self.contains(target) {
            Status::Ok
        } else {
            Status::OffsetOutOfBinary
        }
    }

    /// Returns `None` if the vtable is invalid.
    fn vtable(
        &mut self,
        vtable_offset: u64,
        table_index: usize,
        table_offset: u64,
    ) -> Result<Option<VTable<'a>>, WalkError> {
        let known = self.vtables.get(&vtable_offset);
        if let Some((_, vtable)) = known
            .into_iter()
            .flatten()
            .find(|(index, _)| *index == table_index)
        {
            return Ok(Some(vtable.clone()));
        }
        let is_shared = known.is_some();
        if !is_shared && self.is_in_section(vtable_offset) {
            return Ok(None);
        }

        let table = self.object(table_index)?;
        let name = table.fully_qualified_name();
        const SIZE: &str = "size of this vtable";
        let Some(vtable_size) = self.read_u16(vtable_offset) else {
            let region = self.incomplete(vtable_offset, 2, SIZE);
            self.add_section(vtable_offset, name, SectionType::VTable, vec![region]);
            return Ok(None);
        };
        let size_region = Region::value(vtable_offset, 2, ValueType::U16, SIZE);
        let size_status = if !self.fits(vtable_offset, vtable_size.into()) {
            Status::TooLong
        } else if vtable_size < 4 {
            Status::TooShort
        } else {
            Status::Ok
        };
        if size_status != Status::Ok {
            let region = size_region.status(size_status);
            self.add_section(vtable_offset, name, SectionType::VTable, vec![region]);
            return Ok(None);
        }

        let Some(table_size) = self.read_u16(vtable_offset + 2) else {
            return Ok(None);
        };
        let table_size_status = if !self.fits(table_offset, table_size.into()) {
            Status::TooLong
        } else if table_size < 4 {
            Status::TooShort
        } else {
            Status::Ok
        };
        let mut regions = vec![
            size_region,
            Region::value(
                vtable_offset + 2,
                2,
                ValueType::U16,
                "size of referring table",
            )
            .status(table_size_status),
        ];

        let entry_count = u32::from((vtable_size - 4) / 2);
        let mut fields = BTreeMap::new();
        let mut known_fields = 0;
        for (id, field) in fields_by_id(table) {
            // The binary may be written with an older schema.
            if id >= entry_count {
                break;
            }
            known_fields = id + 1;
            let entry_offset = vtable_offset + 4 + u64::from(id) * 2;
            let Some(offset_from_table) = self.read_u16(entry_offset) else {
                break;
            };
            let mut comment = format!("offset to field `{}` (id: {id})", field.name);
            let mut status = Status::Ok;
            if !self.fits(table_offset, offset_from_table.into()) {
                status = Status::OffsetOutOfBinary;
            } else {
                let entry = Entry {
                    field: Some(field),
                    offset_from_table,
                };
                fields.insert(id, entry);
                if offset_from_table == 0 {
                    if field.must_be_present() {
                        status = Status::RequiredFieldNotPresent;
                    } else {
                        let is_union_type = self
                            .union_of_type_field(field.type_.base_type, &field.type_)
                            .is_some();
                        comment.push_str(&absent_label(field, is_union_type));
                    }
                }
            }
            regions
                .push(Region::value(entry_offset, 2, ValueType::VOffset, comment).status(status));
        }

        // Entries of a newer schema. A corrupt size is not trusted for more
        // than three times the known fields.
        for id in known_fields..entry_count.min(known_fields * 3) {
            let entry_offset = vtable_offset + 4 + u64::from(id) * 2;
            let Some(offset_from_table) = self.read_u16(entry_offset) else {
                break;
            };
            let entry = Entry {
                field: None,
                offset_from_table,
            };
            fields.insert(id, entry);
            let comment = format!("offset to unknown field (id: {id})");
            regions.push(Region::value(entry_offset, 2, ValueType::VOffset, comment));
        }

        if !is_shared {
            self.add_section(vtable_offset, name, SectionType::VTable, regions);
        } else if let Some(section) = self.sections.get_mut(&vtable_offset) {
            let _ = write!(section.name, ", {name}");
        }
        let vtable = VTable { fields, table_size };
        self.vtables
            .entry(vtable_offset)
            .or_default()
            .push((table_index, vtable.clone()));
        Ok(Some(vtable))
    }

    fn build_table(
        &mut self,
        table_offset: u64,
        section_type: SectionType,
        table_index: usize,
        depth: usize,
    ) -> Result<(), WalkError> {
        if self.is_in_section(table_offset) || !self.open_tables.insert(table_offset) {
            return Ok(());
        }
        if depth > MAX_DEPTH {
            return Err(WalkError::MaxDepthExceeded { max: MAX_DEPTH });
        }
        let name = self.object(table_index)?.fully_qualified_name();
        let regions = self.table_regions(table_offset, table_index, depth)?;
        self.open_tables.remove(&table_offset);
        self.add_section(table_offset, name, section_type, regions);
        Ok(())
    }

    fn table_regions(
        &mut self,
        table_offset: u64,
        table_index: usize,
        depth: usize,
    ) -> Result<Vec<Region>, WalkError> {
        const VTABLE: &str = "offset to vtable";
        let Some(relative) = self.read(table_offset).map(i32::from_le_bytes) else {
            return Ok(vec![self.incomplete(table_offset, 4, VTABLE)]);
        };
        let vtable_offset = table_offset.wrapping_sub(i64::from(relative) as u64);
        let vtable_region =
            Region::value(table_offset, 4, ValueType::SOffset, VTABLE).pointing_to(vtable_offset);
        if !self.contains(vtable_offset) {
            return Ok(vec![vtable_region.status(Status::OffsetOutOfBinary)]);
        }
        // Without a vtable, the table is left as bytes that nothing refers to.
        let Some(vtable) = self.vtable(vtable_offset, table_index, table_offset)? else {
            return Ok(Vec::new());
        };

        let mut regions = vec![vtable_region];
        let table_end = (table_offset + u64::from(vtable.table_size)).min(self.len());
        let mut entries: Vec<_> = vtable.fields.iter().collect();
        entries.sort_by_key(|(_, entry)| entry.offset_from_table);
        for (position, (id, entry)) in entries.iter().enumerate() {
            let field_offset = table_offset + u64::from(entry.offset_from_table);
            if entry.offset_from_table == 0 || !self.contains(field_offset) {
                continue;
            }
            if let Some(field) = entry.field {
                self.table_field(
                    &mut regions,
                    table_index,
                    (**id, field),
                    field_offset,
                    (table_offset, &vtable),
                    depth,
                )?;
            } else {
                let end = entries.get(position + 1).map_or(table_end, |(_, next)| {
                    table_offset + u64::from(next.offset_from_table)
                });
                regions.extend(self.unknown_field(field_offset, end));
            }
        }

        let end = regions.last().map_or(table_offset, Region::end);
        if end < table_end {
            regions.push(padding(end, table_end - end));
        }
        Ok(regions)
    }

    /// A field that is not in the schema, which ends at `end`.
    fn unknown_field(&self, offset: u64, end: u64) -> Option<Region> {
        let length = end.checked_sub(offset).filter(|length| *length > 0)?;
        let mut comment = "unknown field".to_string();
        if !self.fits(offset, length) {
            return Some(self.incomplete(offset, length, comment));
        }
        if length == 4 {
            if let Some(relative) = self.read_u32(offset) {
                let target = offset + relative;
                let _ = write!(comment, " <possibly an offset? Check Loc: +0x{target:08X}>");
            }
        }
        Some(Region::bytes(offset, length, ValueType::Unknown, comment))
    }

    fn table_field(
        &mut self,
        regions: &mut Vec<Region>,
        table_index: usize,
        (id, field): (u32, &'a ResolvedField),
        field_offset: u64,
        (table_offset, vtable): (u64, &VTable<'a>),
        depth: usize,
    ) -> Result<(), WalkError> {
        let base_type = field.type_.base_type;
        if base_type.is_scalar() {
            let union = self.union_of_type_field(base_type, &field.type_);
            let type_name = field_type_name(base_type, union.is_some());
            let comment = format!("table field `{}` ({type_name})", field.name);
            regions.push(self.scalar(field_offset, base_type, union, comment));
            return Ok(());
        }
        if base_type == BaseType::BASE_TYPE_STRUCT {
            let index = type_index(&field.type_, &field.name)?;
            self.build_struct(field_offset, regions, &field.name, index, depth)?;
            return Ok(());
        }

        let comment = format!("offset to field `{}`", field.name);
        let (length, value_type, relative) = if field.is_offset_64 {
            let relative = self.read_u64(field_offset);
            (8, ValueType::UOffset64, relative)
        } else {
            (4, ValueType::UOffset, self.read_u32(field_offset))
        };
        let Some(relative) = relative.filter(|relative| *relative != 0) else {
            regions.push(self.incomplete(field_offset, length, comment));
            return Ok(());
        };
        let target = field_offset.saturating_add(relative);
        let region = |comment: String| {
            Region::value(field_offset, length, value_type, comment).pointing_to(target)
        };
        if !self.contains(target) {
            regions.push(region(comment).status(Status::OffsetOutOfBinary));
            return Ok(());
        }

        match base_type {
            BaseType::BASE_TYPE_TABLE => {
                regions.push(region(format!("{comment} (table)")));
                let index = type_index(&field.type_, &field.name)?;
                self.build_table(target, SectionType::Table, index, depth + 1)?;
            }
            BaseType::BASE_TYPE_STRING => {
                regions.push(region(format!("{comment} (string)")));
                let name = self.section_name(table_index, field)?;
                self.build_string(target, name);
            }
            BaseType::BASE_TYPE_VECTOR | BaseType::BASE_TYPE_VECTOR64 => {
                let kind = if base_type == BaseType::BASE_TYPE_VECTOR64 {
                    "vector64"
                } else {
                    "vector"
                };
                regions.push(region(format!("{comment} ({kind})")));
                self.build_vector(
                    target,
                    table_index,
                    (id, field),
                    (table_offset, vtable),
                    depth,
                )?;
            }
            BaseType::BASE_TYPE_UNION => {
                // The type of the union is the field before it.
                let Some(type_entry) = id.checked_sub(1).and_then(|id| vtable.fields.get(&id))
                else {
                    return Ok(());
                };
                let type_offset = table_offset + u64::from(type_entry.offset_from_table);
                let type_type = self.enum_of(&field.type_, &field.name)?.underlying_type;
                let type_type = type_type.base_type;
                let Some(union_type) = self.read_integer(type_offset, type_type) else {
                    let comment = format!("{comment} (union)");
                    let size = type_type.scalar_byte_size() as u64;
                    regions.push(self.incomplete(type_offset, size, comment));
                    return Ok(());
                };
                // An unknown type is reported at the type field.
                if let Some(variant) = self.build_union(target, union_type, field, depth)? {
                    regions.push(region(format!("{comment} (union of type `{variant}`)")));
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn section_name(&self, table_index: usize, field: &ResolvedField) -> Result<String, WalkError> {
        let table = self.object(table_index)?.fully_qualified_name();
        Ok(format!("{table}.{}", field.name))
    }

    /// `union` is given for the type of a union, whose value is then checked.
    fn scalar(
        &self,
        offset: u64,
        base_type: BaseType,
        union: Option<&ResolvedEnum>,
        comment: String,
    ) -> Region {
        let size = base_type.scalar_byte_size() as u64;
        if !self.fits(offset, size) {
            return self.incomplete(offset, size, comment);
        }
        let is_invalid = union.is_some_and(|union| {
            self.read_integer(offset, base_type)
                .is_none_or(|value| !union.values.iter().any(|v| v.value == value))
        });
        Region::value(offset, size, ValueType::of(base_type), comment).status(if is_invalid {
            Status::InvalidUnionType
        } else {
            Status::Ok
        })
    }

    /// Adds the fields of a struct, and returns where it ends.
    fn build_struct(
        &self,
        struct_offset: u64,
        regions: &mut Vec<Region>,
        path: &str,
        index: usize,
        depth: usize,
    ) -> Result<u64, WalkError> {
        if depth > MAX_DEPTH {
            return Err(WalkError::MaxDepthExceeded { max: MAX_DEPTH });
        }
        let object = self.object(index)?;
        let name = object.fully_qualified_name();
        let mut offset = struct_offset;
        for (_, field) in fields_by_id(object) {
            let path = format!("{path}.{}", field.name);
            let ty = &field.type_;
            match ty.base_type {
                BaseType::BASE_TYPE_STRUCT => {
                    let index = type_index(ty, &path)?;
                    offset = self.build_struct(offset, regions, &path, index, depth + 1)?;
                }
                BaseType::BASE_TYPE_ARRAY => {
                    let element = ty.element_type_or_none();
                    for i in 0..ty.fixed_length.unwrap_or(0) {
                        if !element.is_scalar() {
                            let index = type_index(ty, &path)?;
                            offset = self.build_struct(offset, regions, &path, index, depth + 1)?;
                            continue;
                        }
                        let element_name = type_name(element);
                        let comment =
                            format!("array field `{path}`[{i}] of '{name}' ({element_name})");
                        let region = self.scalar(offset, element, None, comment);
                        offset = region.end();
                        let is_complete = region.status == Status::Ok;
                        regions.push(region);
                        if !is_complete {
                            break;
                        }
                    }
                }
                base_type => {
                    let comment = format!(
                        "struct field `{path}` of '{name}' ({})",
                        type_name(base_type)
                    );
                    let region = self.scalar(offset, base_type, None, comment);
                    offset = region.end();
                    regions.push(region);
                }
            }
            let length = u64::from(field.padding.unwrap_or(0));
            if length > 0 && self.contains(offset + length) {
                regions.push(padding(offset, length));
                offset += length;
            }
        }
        Ok(offset)
    }

    fn build_string(&mut self, offset: u64, name: String) {
        if self.is_in_section(offset) {
            return;
        }
        const LENGTH: &str = "length of string";
        let Some(length) = self.read_u32(offset) else {
            let region = self.incomplete(offset, 4, LENGTH);
            self.add_section(offset, name, SectionType::String, vec![region]);
            return;
        };
        let length_region = Region::value(offset, 4, ValueType::U32, LENGTH);
        let regions = if self.fits(offset, 4 + length + 1) {
            let content = offset + 4;
            vec![
                length_region,
                Region::bytes(content, length, ValueType::Char, "string literal"),
                Region::value(content + length, 1, ValueType::Char, "string terminator"),
            ]
        } else {
            vec![length_region.status(Status::TooLong)]
        };
        self.add_section(offset, name, SectionType::String, regions);
    }

    fn build_vector(
        &mut self,
        vector_offset: u64,
        table_index: usize,
        (id, field): (u32, &'a ResolvedField),
        (table_offset, vtable): (u64, &VTable<'a>),
        depth: usize,
    ) -> Result<(), WalkError> {
        if self.is_in_section(vector_offset) {
            return Ok(());
        }
        const LENGTH: &str = "length of vector (# items)";
        let name = self.section_name(table_index, field)?;
        let is_64_bit = field.type_.base_type == BaseType::BASE_TYPE_VECTOR64;
        let (length_size, length_type, section_type, length) = if is_64_bit {
            let length = self.read_u64(vector_offset);
            (8, ValueType::U64, SectionType::Vector64, length)
        } else {
            let length = self.read_u32(vector_offset);
            (4, ValueType::U32, SectionType::Vector, length)
        };
        let Some(length) = length else {
            let region = self.incomplete(vector_offset, 4, LENGTH);
            self.add_section(vector_offset, name, SectionType::Vector, vec![region]);
            return Ok(());
        };
        let length_region = Region::value(vector_offset, length_size, length_type, LENGTH);
        let element = field.type_.element_type_or_none();
        let element_size = match element {
            BaseType::BASE_TYPE_STRUCT => {
                let object = self.object(type_index(&field.type_, &field.name)?)?;
                object.byte_size.map_or(0, |size| size.max(0) as u64)
            }
            element if element.is_scalar() => element.scalar_byte_size() as u64,
            _ => 4,
        };
        let size = length
            .checked_mul(element_size)
            .and_then(|size| size.checked_add(length_size));
        if !size.is_some_and(|size| self.fits(vector_offset, size)) {
            let region = length_region.status(Status::TooLong);
            self.add_section(vector_offset, name, SectionType::Vector, vec![region]);
            return Ok(());
        }

        let mut regions = vec![length_region];
        let first = vector_offset + length_size;
        // All elements are inside the binary, as checked above.
        let elements = (0..length).map(|i| (i, first + i * element_size));
        match element {
            BaseType::BASE_TYPE_STRUCT => {
                let index = type_index(&field.type_, &field.name)?;
                for (i, offset) in elements {
                    self.build_struct(offset, &mut regions, &format!("[{i}]"), index, depth)?;
                }
            }
            BaseType::BASE_TYPE_TABLE => {
                let index = type_index(&field.type_, &field.name)?;
                for (i, offset) in elements {
                    let target = offset + self.read_u32(offset).unwrap_or(0);
                    let mut status = self.offset_status(target);
                    if target == table_offset {
                        status = Status::Cycle;
                    }
                    let is_ok = status == Status::Ok;
                    let comment = format!("offset to table[{i}]");
                    let region = Region::value(offset, 4, ValueType::UOffset, comment);
                    regions.push(region.pointing_to(target).status(status));
                    if is_ok {
                        self.build_table(target, SectionType::Table, index, depth + 1)?;
                    }
                }
            }
            BaseType::BASE_TYPE_STRING => {
                for (i, offset) in elements {
                    let target = offset + self.read_u32(offset).unwrap_or(0);
                    let status = self.offset_status(target);
                    let is_ok = status == Status::Ok;
                    let comment = format!("offset to string[{i}]");
                    let region = Region::value(offset, 4, ValueType::UOffset, comment);
                    regions.push(region.pointing_to(target).status(status));
                    if is_ok {
                        self.build_string(target, name.clone());
                    }
                }
            }
            BaseType::BASE_TYPE_UNION => {
                // The types are a vector of their own, in the field before.
                let type_type = self.enum_of(&field.type_, &field.name)?.underlying_type;
                let type_type = type_type.base_type;
                let type_size = type_type.scalar_byte_size() as u64;
                let types_entry = id.checked_sub(1).and_then(|id| vtable.fields.get(&id));
                let types = types_entry.and_then(|entry| {
                    let offset = table_offset + u64::from(entry.offset_from_table);
                    Some(offset + self.read_u32(offset)? + 4)
                });
                for (i, offset) in elements {
                    let Some(types) = types else { break };
                    let target = offset + self.read_u32(offset).unwrap_or(0);
                    let comment = format!("offset to union[{i}]");
                    let region = |comment| {
                        Region::value(offset, 4, ValueType::UOffset, comment).pointing_to(target)
                    };
                    if !self.contains(target) {
                        regions.push(region(comment).status(Status::OffsetOutOfBinary));
                        continue;
                    }
                    let union_type = self.read_integer(types + i * type_size, type_type);
                    let Some(union_type) = union_type else {
                        regions.push(region(comment).status(Status::Incomplete(type_size)));
                        continue;
                    };
                    // An unknown type is reported in the vector of types.
                    if let Some(variant) = self.build_union(target, union_type, field, depth)? {
                        regions.push(region(format!("{comment} (`{variant}`)")));
                    }
                }
            }
            element if element.is_scalar() => {
                let union = self.union_of_type_field(element, &field.type_);
                for (i, offset) in elements {
                    regions.push(self.scalar(offset, element, union, format!("value[{i}]")));
                }
            }
            _ => {}
        }
        self.add_section(vector_offset, name, section_type, regions);
        Ok(())
    }

    /// Returns the name of the variant, or `None` if the type is unknown.
    fn build_union(
        &mut self,
        offset: u64,
        union_type: i64,
        field: &ResolvedField,
        depth: usize,
    ) -> Result<Option<String>, WalkError> {
        let union = self.enum_of(&field.type_, &field.name)?;
        let variant = union
            .values
            .iter()
            .find(|variant| variant.value == union_type);
        let Some(variant) = variant else {
            return Ok(None);
        };
        let name = Some(variant.name.replace('.', "_"));
        if self.is_in_section(offset) {
            return Ok(name);
        }
        match &variant.union_type {
            Some(ty) if ty.base_type == BaseType::BASE_TYPE_TABLE => {
                let index = type_index(ty, &variant.name)?;
                self.build_table(offset, SectionType::Table, index, depth + 1)?;
            }
            Some(ty) if ty.base_type == BaseType::BASE_TYPE_STRUCT => {
                let index = type_index(ty, &variant.name)?;
                let mut regions = Vec::new();
                self.build_struct(offset, &mut regions, &field.name, index, depth + 1)?;
                let object = self.object(index)?.fully_qualified_name();
                let section_name = format!("{object}.{}", field.name);
                self.add_section(offset, section_name, SectionType::Union, regions);
            }
            // `flatc` does not annotate the content of a string either.
            _ => {}
        }
        Ok(name)
    }

    /// Fills the gaps between the regions of every section.
    fn add_missing_regions(&mut self) {
        for section in self.sections.values_mut() {
            let mut gaps = Vec::new();
            for pair in section.regions.windows(2) {
                let (start, end) = (pair[0].end(), pair[1].offset);
                if start >= end {
                    continue;
                }
                let is_zero = self.binary[start as usize..end as usize]
                    .iter()
                    .all(|byte| *byte == 0);
                gaps.push(if is_zero {
                    padding(start, end - start)
                } else {
                    Region::bytes(start, end - start, ValueType::Unknown, "padding")
                        .status(Status::NoReferences)
                });
            }
            section.regions.extend(gaps);
            section.regions.sort_by_key(|region| region.offset);
        }
    }

    /// Fills the gaps between the sections.
    fn add_missing_sections(&mut self) {
        let mut gaps = Vec::new();
        let mut offset = 0;
        for (start, section) in &self.sections {
            if offset < *start {
                gaps.push((offset, start - offset));
            }
            offset = section.end();
        }
        if offset < self.len() {
            gaps.push((offset, self.len() - offset));
        }
        for (offset, length) in gaps {
            // `flatc` leaves out a single byte, such as the padding after a
            // string.
            if length == 1 {
                continue;
            }
            let is_long = length >= 8;
            if self.bytes(offset, length).iter().all(|byte| *byte == 0) {
                let region = padding(offset, length).status(if is_long {
                    Status::PaddingLength
                } else {
                    Status::Ok
                });
                self.add_section(offset, "", SectionType::Padding, vec![region]);
            } else {
                let region = Region::bytes(offset, length, ValueType::Unknown, "unknown");
                let region = region.status(if is_long {
                    Status::NoReferences
                } else {
                    Status::CorruptedPadding
                });
                let name = "no known references";
                self.add_section(offset, name, SectionType::Unknown, vec![region]);
            }
        }
    }
}

fn padding(offset: u64, length: u64) -> Region {
    Region::bytes(offset, length, ValueType::U8, "padding")
}

pub(crate) fn is_printable(byte: u8) -> bool {
    (0x20..0x7F).contains(&byte)
}

fn type_index(ty: &ResolvedType, context: &str) -> Result<usize, WalkError> {
    ty.index
        .and_then(|index| usize::try_from(index).ok())
        .ok_or_else(|| WalkError::MissingTypeIndex {
            context: context.to_string(),
        })
}

fn fields_by_id(object: &ResolvedObject) -> Vec<(u32, &ResolvedField)> {
    let mut fields: Vec<_> = object
        .fields
        .iter()
        .zip(0..)
        .map(|(field, position)| (field.id.unwrap_or(position), field))
        .collect();
    fields.sort_by_key(|(id, _)| *id);
    fields
}

/// What a reader gets for a field that is not in the table.
fn absent_label(field: &ResolvedField, is_union_type: bool) -> String {
    let base_type = field.type_.base_type;
    let name = field_type_name(base_type, is_union_type);
    if !base_type.is_scalar() {
        return format!(" <null> ({name})");
    }
    let is_float = matches!(
        base_type,
        BaseType::BASE_TYPE_FLOAT | BaseType::BASE_TYPE_DOUBLE
    );
    if is_float {
        // A binary schema, which upstream reads, has no -0.
        let default = field.default_real.unwrap_or(0.0) + 0.0;
        let default = if default.is_nan() {
            "nan".to_string()
        } else {
            format!("{default:.6}")
        };
        format!(" <defaults to {default}> ({name})")
    } else {
        let default = field.default_integer.unwrap_or(0);
        format!(" <defaults to {default}> ({name})")
    }
}

/// The type field of a union is a `UType` in `reflection.fbs`, also if the
/// union has an underlying type.
fn field_type_name(base_type: BaseType, is_union_type: bool) -> &'static str {
    if is_union_type {
        "UType"
    } else {
        type_name(base_type)
    }
}

/// The name of a type in `reflection.fbs`.
fn type_name(base_type: BaseType) -> &'static str {
    match base_type {
        BaseType::BASE_TYPE_NONE => "None",
        BaseType::BASE_TYPE_U_TYPE => "UType",
        BaseType::BASE_TYPE_BOOL => "Bool",
        BaseType::BASE_TYPE_BYTE => "Byte",
        BaseType::BASE_TYPE_U_BYTE => "UByte",
        BaseType::BASE_TYPE_SHORT => "Short",
        BaseType::BASE_TYPE_U_SHORT => "UShort",
        BaseType::BASE_TYPE_INT => "Int",
        BaseType::BASE_TYPE_U_INT => "UInt",
        BaseType::BASE_TYPE_LONG => "Long",
        BaseType::BASE_TYPE_U_LONG => "ULong",
        BaseType::BASE_TYPE_FLOAT => "Float",
        BaseType::BASE_TYPE_DOUBLE => "Double",
        BaseType::BASE_TYPE_STRING => "String",
        BaseType::BASE_TYPE_VECTOR => "Vector",
        BaseType::BASE_TYPE_TABLE | BaseType::BASE_TYPE_STRUCT => "Obj",
        BaseType::BASE_TYPE_UNION => "Union",
        BaseType::BASE_TYPE_ARRAY => "Array",
        BaseType::BASE_TYPE_VECTOR64 => "Vector64",
    }
}
