//! A FlatBuffers builder without generated types, for buffers whose layout is
//! only known from a schema.
//!
//! It is a port of `FlatBufferBuilder` of upstream's `flatbuffer_builder.h`
//! (Apache-2.0), so that a buffer built by the same calls has the same bytes.
//! The builder of the `flatbuffers` crate has no 64-bit offsets.

use std::collections::HashMap;

/// Where an object starts, counted from the end of the buffer.
pub(crate) type Position = usize;

/// The offset of the first field in a vtable.
const FIRST_SLOT: usize = 4;

const INITIAL_SIZE: usize = 1024;

/// What is too large for the format.
#[derive(Debug, Clone, thiserror::Error)]
pub enum BuilderError {
    #[error("the buffer is too large: {0} bytes or elements do not fit in 32 bits")]
    Buffer(usize),

    #[error("a table is too large: {0} bytes do not fit in 16 bits")]
    Table(usize),

    #[error("the number {0} does not fit in 16 bits")]
    Number(u64),
}

/// The size of the length of a vector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LengthSize {
    Four,
    Eight,
}

impl LengthSize {
    fn bytes(self) -> usize {
        match self {
            Self::Four => 4,
            Self::Eight => 8,
        }
    }
}

/// A table that is being built. Its fields are written to the builder in
/// between [`FlatBuilder::start_table`] and [`FlatBuilder::end_table`].
pub(crate) struct Table {
    end: Position,
    /// The slot and the position of each field.
    fields: Vec<(usize, Position)>,
}

pub(crate) struct FlatBuilder {
    /// The buffer is built from its end. What is in front of `head` is free.
    buffer: Vec<u8>,
    head: usize,
    min_align: usize,
    vtables: Vec<Position>,
    shared_strings: HashMap<Vec<u8>, Position>,
    /// Memory for the next table, which one table after the other uses.
    spare_fields: Vec<(usize, Position)>,
    spare_vtable: Vec<u8>,
}

impl FlatBuilder {
    pub(crate) fn new() -> Self {
        Self {
            buffer: vec![0; INITIAL_SIZE],
            head: INITIAL_SIZE,
            min_align: 1,
            vtables: Vec::new(),
            shared_strings: HashMap::new(),
            spare_fields: Vec::new(),
            spare_vtable: Vec::new(),
        }
    }

    /// The position of what was written last.
    pub(crate) fn position(&self) -> Position {
        self.buffer.len() - self.head
    }

    /// The bytes that start at `position`.
    fn at(&mut self, position: Position) -> &mut [u8] {
        let start = self.buffer.len() - position;
        &mut self.buffer[start..]
    }

    /// Make room for `count` more bytes, and return it.
    fn extend(&mut self, count: usize) -> &mut [u8] {
        if count > self.head {
            self.grow(count);
        }
        self.head -= count;
        &mut self.buffer[self.head..self.head + count]
    }

    fn grow(&mut self, count: usize) {
        let used = self.position();
        let size = (used + count).max(2 * self.buffer.len());
        let mut larger = vec![0; size];
        larger[size - used..].copy_from_slice(&self.buffer[self.head..]);
        self.buffer = larger;
        self.head = size - used;
    }

    /// The alignment that the finished buffer needs.
    pub(crate) fn min_align(&self) -> usize {
        self.min_align
    }

    fn pad(&mut self, count: usize) {
        if count > 0 {
            self.extend(count).fill(0);
        }
    }

    pub(crate) fn align(&mut self, alignment: usize) {
        self.min_align = self.min_align.max(alignment);
        self.pad(self.position().next_multiple_of(alignment) - self.position());
    }

    /// Align so that what follows `length` more bytes is aligned.
    pub(crate) fn align_before(&mut self, length: usize, alignment: usize) {
        if length == 0 {
            return;
        }
        self.min_align = self.min_align.max(alignment);
        let end = self.position() + length;
        self.pad(end.next_multiple_of(alignment) - end);
    }

    pub(crate) fn push_bytes(&mut self, bytes: &[u8]) {
        self.extend(bytes.len()).copy_from_slice(bytes);
    }

    /// Write a little endian scalar, aligned to its size.
    pub(crate) fn push_scalar(&mut self, bytes: &[u8]) {
        self.align(bytes.len().max(1));
        self.push_bytes(bytes);
    }

    pub(crate) fn push_offset(&mut self, target: Position) -> Result<(), BuilderError> {
        self.align(4);
        let offset = self.position() - target + 4;
        self.push_bytes(&to_u32(offset)?.to_le_bytes());
        Ok(())
    }

    pub(crate) fn push_offset64(&mut self, target: Position) {
        self.align(8);
        let offset = self.position() - target + 8;
        self.push_bytes(&(offset as u64).to_le_bytes());
    }

    // -------------------------------------------------------------------
    // Vectors and strings
    // -------------------------------------------------------------------

    /// Align for a vector whose elements take `length` bytes. The elements are
    /// written next, from the last to the first.
    pub(crate) fn start_vector(&mut self, length: usize, alignment: usize, size: LengthSize) {
        self.align_before(length, size.bytes());
        self.align_before(length, alignment);
    }

    pub(crate) fn end_vector(
        &mut self,
        count: usize,
        size: LengthSize,
    ) -> Result<Position, BuilderError> {
        match size {
            LengthSize::Four => self.push_scalar(&to_u32(count)?.to_le_bytes()),
            LengthSize::Eight => self.push_scalar(&(count as u64).to_le_bytes()),
        }
        Ok(self.position())
    }

    pub(crate) fn create_byte_vector(
        &mut self,
        bytes: &[u8],
        size: LengthSize,
    ) -> Result<Position, BuilderError> {
        self.start_vector(bytes.len(), 1, size);
        self.push_bytes(bytes);
        self.end_vector(bytes.len(), size)
    }

    pub(crate) fn create_offset_vector(
        &mut self,
        targets: &[Position],
    ) -> Result<Position, BuilderError> {
        self.start_vector(targets.len() * 4, 4, LengthSize::Four);
        for target in targets.iter().rev() {
            self.push_offset(*target)?;
        }
        self.end_vector(targets.len(), LengthSize::Four)
    }

    pub(crate) fn create_string(
        &mut self,
        text: impl AsRef<[u8]>,
    ) -> Result<Position, BuilderError> {
        let text = text.as_ref();
        self.align_before(text.len() + 1, 4);
        self.pad(1);
        self.push_bytes(text);
        self.end_vector(text.len(), LengthSize::Four)
    }

    /// Like [`Self::create_string`], but equal strings are stored once.
    pub(crate) fn create_shared_string(
        &mut self,
        text: impl AsRef<[u8]>,
    ) -> Result<Position, BuilderError> {
        let text = text.as_ref();
        if let Some(position) = self.shared_strings.get(text) {
            return Ok(*position);
        }
        let position = self.create_string(text)?;
        self.shared_strings.insert(text.to_vec(), position);
        Ok(position)
    }

    // -------------------------------------------------------------------
    // Tables
    // -------------------------------------------------------------------

    pub(crate) fn start_table(&mut self) -> Table {
        Table {
            end: self.position(),
            fields: std::mem::take(&mut self.spare_fields),
        }
    }

    /// Record that field `id` of the table is what was written last.
    pub(crate) fn track_field(&self, table: &mut Table, id: usize) {
        table.fields.push((FIRST_SLOT + 2 * id, self.position()));
    }

    pub(crate) fn end_table(&mut self, mut table: Table) -> Result<Position, BuilderError> {
        self.push_scalar(&0_i32.to_le_bytes());
        let start = self.position();

        let last_slot = table.fields.iter().map(|(slot, _)| *slot).max();
        let mut vtable = std::mem::take(&mut self.spare_vtable);
        vtable.clear();
        vtable.resize(last_slot.map_or(FIRST_SLOT, |slot| slot + 2), 0);
        let mut set = |slot: usize, value: usize| -> Result<(), BuilderError> {
            let value = u16::try_from(value).map_err(|_| BuilderError::Table(value))?;
            vtable[slot..slot + 2].copy_from_slice(&value.to_le_bytes());
            Ok(())
        };
        set(0, last_slot.map_or(FIRST_SLOT, |slot| slot + 2))?;
        set(2, start - table.end)?;
        for (slot, position) in table.fields.drain(..) {
            set(slot, start - position)?;
        }
        self.spare_fields = table.fields;

        let mut known = self.vtables.iter().copied();
        let same = known.find(|position| self.starts_with(*position, &vtable));
        let vtable_position = same.unwrap_or_else(|| {
            self.push_bytes(&vtable);
            self.vtables.push(self.position());
            self.position()
        });
        self.spare_vtable = vtable;
        let distance = vtable_position as i64 - start as i64;
        let distance = i32::try_from(distance)
            .map_err(|_| BuilderError::Buffer(distance.unsigned_abs() as usize))?;
        self.at(start)[..4].copy_from_slice(&distance.to_le_bytes());
        Ok(start)
    }

    fn starts_with(&self, position: Position, bytes: &[u8]) -> bool {
        // The size at the start of a vtable differs if the length does.
        self.buffer[self.buffer.len() - position..].starts_with(bytes)
    }

    /// Write the root offset, and return the buffer.
    pub(crate) fn finish(
        mut self,
        root: Position,
        file_identifier: Option<[u8; 4]>,
        size_prefixed: bool,
    ) -> Result<Vec<u8>, BuilderError> {
        let header = [true, file_identifier.is_some(), size_prefixed];
        let header = 4 * header.into_iter().filter(|part| *part).count();
        self.align_before(header, self.min_align);
        if let Some(identifier) = file_identifier {
            self.push_bytes(&identifier);
        }
        self.push_offset(root)?;
        if size_prefixed {
            let size = to_u32(self.position())?;
            self.push_bytes(&size.to_le_bytes());
        }
        self.buffer.drain(..self.head);
        Ok(self.buffer)
    }
}

fn to_u32(value: usize) -> Result<u32, BuilderError> {
    u32::try_from(value).map_err(|_| BuilderError::Buffer(value))
}
