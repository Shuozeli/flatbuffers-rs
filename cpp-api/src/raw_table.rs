//! Reads tables that are only known by their address, as C++ does.

/// A table at an address. Whoever makes one promises that it and all that it
/// refers to is valid.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct RawTable(*const u8);

impl RawTable {
    /// # Safety
    ///
    /// `address` must be the one of a valid table that stays valid during the
    /// use of the result, as must be all that the table refers to.
    pub unsafe fn new(address: *const u8) -> Self {
        Self(address)
    }

    pub fn address(self) -> *const u8 {
        self.0
    }

    /// Where the vtable starts, and how long it is.
    pub fn vtable(self) -> (*const u8, usize) {
        // SAFETY: a valid table starts with the distance to its vtable, which
        // starts with its size.
        unsafe {
            let vtable = self.0.offset(-(read_i32(self.0) as isize));
            (vtable, usize::from(read_u16(vtable)))
        }
    }

    /// The address of the field with this offset in the vtable.
    pub fn field(self, vtable_offset: u16) -> Option<*const u8> {
        let (vtable, size) = self.vtable();
        if usize::from(vtable_offset) + 2 > size {
            return None;
        }
        // SAFETY: the entry is inside of the vtable, and what it says is inside
        // of the table.
        unsafe {
            let offset = read_u16(vtable.add(usize::from(vtable_offset)));
            (offset != 0).then(|| self.0.add(usize::from(offset)))
        }
    }

    /// What the offset in this field points to.
    pub fn pointer(self, vtable_offset: u16) -> Option<*const u8> {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset).map(|at| unsafe { follow(at) })
    }

    pub fn table(self, vtable_offset: u16) -> Option<Self> {
        self.pointer(vtable_offset).map(Self)
    }

    /// The elements of a vector of tables.
    pub fn tables(self, vtable_offset: u16) -> impl ExactSizeIterator<Item = Self> {
        let vector = self.pointer(vtable_offset);
        // SAFETY: a valid vector starts with its length.
        let length = vector.map_or(0, |vector| unsafe { read_u32(vector) } as usize);
        (0..length).map(move |index| {
            // There is no element without a vector.
            let vector = vector.unwrap_or(std::ptr::null());
            // SAFETY: `index` is less than the length.
            Self(unsafe { follow(vector.add(4 + 4 * index)) })
        })
    }

    /// One of [`Self::tables`], without going through those before it.
    pub fn table_at(self, vtable_offset: u16, index: usize) -> Option<Self> {
        let vector = self.pointer(vtable_offset)?;
        // SAFETY: a valid vector starts with its length, and `index` is less.
        unsafe {
            let length = read_u32(vector) as usize;
            (index < length).then(|| Self(follow(vector.add(4 + 4 * index))))
        }
    }

    pub fn string(self, vtable_offset: u16) -> &'static [u8] {
        let string = self.pointer(vtable_offset);
        // SAFETY: a valid string. The callers do not keep it.
        string.map_or(&[], |string| unsafe { bytes(string) })
    }

    pub fn bool(self, vtable_offset: u16) -> bool {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset)
            .is_some_and(|at| unsafe { *at } != 0)
    }

    pub fn u8(self, vtable_offset: u16) -> u8 {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset).map_or(0, |at| unsafe { *at })
    }

    pub fn u16(self, vtable_offset: u16) -> u16 {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset)
            .map_or(0, |at| unsafe { read_u16(at) })
    }

    pub fn i32(self, vtable_offset: u16, default: i32) -> i32 {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset)
            .map_or(default, |at| unsafe { read_i32(at) })
    }

    pub fn i64(self, vtable_offset: u16) -> i64 {
        // SAFETY: the field of a valid table.
        self.field(vtable_offset)
            .map_or(0, |at| i64::from_le_bytes(unsafe { read(at) }))
    }
}

/// # Safety
///
/// `at` must be valid for `N` bytes.
pub unsafe fn read<const N: usize>(at: *const u8) -> [u8; N] {
    // SAFETY: as promised by the caller; bytes have no alignment.
    unsafe { at.cast::<[u8; N]>().read() }
}

/// # Safety
///
/// `at` must be valid for 2 bytes.
pub unsafe fn read_u16(at: *const u8) -> u16 {
    // SAFETY: as promised by the caller.
    u16::from_le_bytes(unsafe { read(at) })
}

/// # Safety
///
/// `at` must be valid for 4 bytes.
pub unsafe fn read_u32(at: *const u8) -> u32 {
    // SAFETY: as promised by the caller.
    u32::from_le_bytes(unsafe { read(at) })
}

/// # Safety
///
/// `at` must be valid for 4 bytes.
pub unsafe fn read_i32(at: *const u8) -> i32 {
    // SAFETY: as promised by the caller.
    i32::from_le_bytes(unsafe { read(at) })
}

/// What the offset at `at` points to.
///
/// # Safety
///
/// `at` must be the address of a valid offset.
pub unsafe fn follow(at: *const u8) -> *const u8 {
    // SAFETY: as promised by the caller.
    unsafe { at.add(read_u32(at) as usize) }
}

/// The content of a string, or of a vector of bytes.
///
/// # Safety
///
/// `string` must be the address of a valid string that is valid during `'a`.
pub unsafe fn bytes<'a>(string: *const u8) -> &'a [u8] {
    // SAFETY: as promised by the caller.
    unsafe { std::slice::from_raw_parts(string.add(4), read_u32(string) as usize) }
}
