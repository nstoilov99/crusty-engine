// The script's side of the boundary, only ever compiled as generated code.

/// Carried by the unwind out of a failing script.
pub struct Failure(pub u32, pub String);

#[cold]
#[inline(never)]
pub fn fail(line: u32, why: String) -> ! {
    // Not `panic!`: that prints before anyone can say which script it was.
    std::panic::resume_unwind(Box::new(Failure(line, why)))
}

/// Notes how far the loop got (rows, moved), but only when it unwinds.
pub struct OnUnwind<'a>(pub (usize, usize), pub &'a core::cell::Cell<(usize, usize)>);
impl Drop for OnUnwind<'_> {
    fn drop(&mut self) {
        self.1.set(self.0)
    }
}

#[derive(Clone, Copy)]
pub struct Cx {
    pub row: *mut Row,
    pub position: *mut Vec3,
    pub host: *mut Host,
    /// Lives in the loop, where it costs nothing.
    pub moved: *mut bool,
    /// The entity it looked at last, and where that is: lives there too.
    pub last: *mut Last,
}

pub type Last = (u64, *const Vec3);
/// Entity 0 does not exist.
pub const NOBODY: Last = (0, core::ptr::null());

impl Cx {
    /// # Safety
    /// `i` is a row of `b`.
    #[inline(always)]
    pub unsafe fn of(b: &Batch, i: usize, moved: *mut bool, last: *mut Last) -> Self {
        Self { row: b.rows.add(i), position: b.positions.add(i * b.stride) as *mut Vec3, host: b.host, moved, last }
    }
    #[inline(always)]
    pub fn entity(&self) -> Entity {
        unsafe { Entity::new_unchecked((*self.row).entity) }
    }
    #[inline(always)]
    pub fn position(&self) -> Vec3 {
        unsafe { *self.position }
    }
    #[inline(always)]
    pub fn position_mut(&self) -> &mut Vec3 {
        unsafe {
            *self.moved = true;
            &mut *self.position
        }
    }
    #[inline(always)]
    pub fn position_of(&self, e: Entity) -> Option<Vec3> {
        unsafe {
            if (*self.last).0 != e.get() {
                let seen = &raw mut (*self.host).seen[e.get() as usize % SEEN];
                if (*seen).entity != e.get() {
                    self.look_up(e, seen);
                }
                *self.last = (e.get(), (*seen).position);
            }
            (*self.last).1.as_ref().copied()
        }
    }
    #[cold]
    #[inline(never)]
    unsafe fn look_up(&self, e: Entity, seen: *mut Seen) {
        let position = ((*self.host).position)((*self.host).ctx, e.get());
        *seen = Seen { entity: e.get(), position };
    }
    /// A handle, if what it points at still exists.
    #[inline]
    pub fn live(&self, e: Option<Entity>) -> Option<Entity> {
        e.filter(|e| self.position_of(*e).is_some())
    }
    #[inline]
    pub fn there(&self, e: Entity, line: u32) -> Vec3 {
        match self.position_of(e) {
            Some(p) => p,
            None => fail(line, "that entity no longer exists; check it with `is Entity`".into()),
        }
    }
    pub fn find(&self, name: &str) -> Option<Entity> {
        Entity::new(unsafe { ((*self.host).find)((*self.host).ctx, name.as_ptr(), name.len()) })
    }
    pub fn print(&self, text: &str) {
        unsafe { ((*self.host).print)((*self.host).ctx, (*self.row).entity, text.as_ptr(), text.len()) }
    }
    #[cold]
    pub fn stop(&self, e: Box<dyn std::any::Any + Send>) {
        let (line, why) = match e.downcast::<Failure>() {
            Ok(f) => (f.0, f.1),
            Err(_) => (0, "internal error in the compiled script".to_string()),
        };
        unsafe {
            (*self.row).flags |= STOPPED;
            ((*self.host).failed)((*self.host).ctx, (*self.row).entity, line, why.as_ptr(), why.len())
        }
    }
}

/// Whatever calls it is rarely reached, and the compiler lays the code out so.
#[cold]
pub fn cold() {}

/// The first `n` rows moved, and then one did not: write them down after all.
/// # Safety
/// `b` has `n` rows and room for as many.
#[cold]
#[inline(never)]
pub unsafe fn everybody(b: &Batch, n: usize) {
    for j in 0..n {
        *b.moved.add(j) = (*b.rows.add(j)).entity;
    }
}
