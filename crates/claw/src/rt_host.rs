// The boundary between a compiled script library and the engine. Everything
// here is `repr(C)`: the two sides are separate compilations and may even come
// from different compiler versions.

use super::rt_core::Vec3;
use core::ffi::c_void;

/// Raised with every change to this file, checked when a library is loaded.
pub const ABI_VERSION: u32 = 4;

/// `Row::flags`: `Start` has run to its end.
pub const STARTED: u16 = 1;
/// `Row::flags`: the script failed and does not run until it is reloaded.
pub const STOPPED: u16 = 2;

/// One running script, as a component on its entity.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct Row {
    pub entity: u64,
    /// Which script this row runs; the engine numbers them.
    /// It and the two below are read as one, see [`Row::word`].
    pub script: u16,
    pub flags: u16,
    /// Where its fields are, counted in states of that script.
    pub slot: u32,
}

// `Row::word` reads the second half.
const _: () = assert!(core::mem::size_of::<Row>() == 16);

impl Row {
    /// What to add to [`Row::word`] for the slot after it.
    pub const NEXT_SLOT: u64 = if cfg!(target_endian = "little") {
        1 << 32
    } else {
        1
    };

    pub const fn new(entity: u64, script: u16, flags: u16, slot: u32) -> Self {
        Self {
            entity,
            script,
            flags,
            slot,
        }
    }

    /// `script`, `flags` and `slot` in one, so that one test covers them all.
    /// # Safety
    /// `row` leads to one.
    #[inline(always)]
    pub unsafe fn word(row: *const Row) -> u64 {
        row.cast::<u64>().add(1).read()
    }
}

/// What a script may ask of the engine.
#[repr(C)]
pub struct Host {
    pub ctx: *mut c_void,
    /// Where a live entity's position is; null if there is none.
    pub position: unsafe extern "C" fn(*mut c_void, u64) -> *const Vec3,
    /// The entity with this name, or 0.
    pub find: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> u64,
    pub print: unsafe extern "C" fn(*mut c_void, u64, *const u8, usize),
    /// A script stopped: entity, line in the `.claw` file, reason.
    pub failed: unsafe extern "C" fn(*mut c_void, u64, u32, *const u8, usize),
    /// Answers of `position`, by the low bits of the entity. Many scripts look
    /// at few entities, and nothing moves in memory while scripts run.
    pub seen: [Seen; SEEN],
}

pub const SEEN: usize = 64;

/// Entity 0 does not exist, so zeroes are an empty entry.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Seen {
    pub entity: u64,
    pub position: *const Vec3,
}

impl Seen {
    pub const NONE: Self = Self {
        entity: 0,
        position: core::ptr::null(),
    };
}

/// Entities that lie next to each other in memory, run in one call.
#[repr(C)]
pub struct Batch {
    pub rows: *mut Row,
    pub len: usize,
    /// The first position, and the bytes from one to the next.
    pub positions: *mut u8,
    pub stride: usize,
    /// The fields of every instance of this script.
    pub states: *mut u8,
    pub script: u16,
    pub dt: f32,
    /// Filled by the script: who moved, and how many. Has room for `len`. If
    /// every row it ran moved, it counts them and writes nobody down.
    pub moved: *mut u64,
    pub moved_len: *mut usize,
    pub host: *mut Host,
}

/// Text in the library's read-only data.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    pub ptr: *const u8,
    pub len: usize,
}

impl Text {
    pub const fn new(s: &'static str) -> Self {
        Self {
            ptr: s.as_ptr(),
            len: s.len(),
        }
    }
    /// # Safety
    /// The library it came from must still be loaded.
    pub unsafe fn get(&self) -> &'static str {
        core::str::from_utf8_unchecked(core::slice::from_raw_parts(self.ptr, self.len))
    }
}

/// A field, so that its value can move into the next version of the script.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Field {
    pub name: Text,
    pub ty: Text,
    pub offset: usize,
    pub size: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Module {
    pub abi: u32,
    pub name: Text,
    pub size: usize,
    pub align: usize,
    pub fields: *const Field,
    pub field_count: usize,
    /// Functions marked `[Node]`, by the index `call` takes.
    pub nodes: *const Text,
    pub node_count: usize,
    /// Writes the default fields and says 0, or the line that failed. Always
    /// the same answer: defaults see neither the world nor other fields.
    pub init: unsafe extern "C" fn(*mut u8) -> u32,
    /// Runs rows up to the first one that has stopped or belongs to another
    /// script, and says how many. One that fails ends the call, and counts as
    /// run.
    pub update: unsafe extern "C" fn(*const Batch) -> usize,
    /// Calls a node function on the first row. Arguments are 16 bytes each.
    pub call: unsafe extern "C" fn(*const Batch, usize, *const [u32; 4]),
}
